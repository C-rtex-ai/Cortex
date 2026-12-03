//! Contract between the Core and an agent runtime (Plan §10.3), version
//! [`RUNTIME_CONTRACT_VERSION`]. Everything specific to a CLI (executable,
//! flags, protocol, message names, output format) lives only in the adapter
//! that implements it; the Core sees identity, declared capabilities, health,
//! sessions, readiness and normalized events, never raw CLI output.
//!
//! A new runtime is added by implementing [`AgentRuntime`] and
//! [`RuntimeSession`], registering the adapter in the composition root and
//! passing the reusable suite `testing::runtime_contract`, without any change
//! to the Core (Plan §10.5). The contract:
//!
//! - `identity`, `capabilities` and `models` are declarations: fixed for the
//!   adapter (only the detected CLI version may appear later), cheap, never
//!   blocking. Every capability defaults to not supported; an operation whose
//!   capability is not declared is refused with `runtime.capability_missing`
//!   ([`capability_missing`]), never simulated.
//! - `health` says whether the runtime can start now and why not, with a
//!   remediation. It launches no process; the Core calls it off every lock,
//!   with its own timeout, and never from a write use case.
//! - `start` validates the Agent's config, then returns once the runtime is
//!   launched through the `ProcessPort`: the session's process for a
//!   [`ProcessStrategy::Persistent`] runtime, or what proves readiness, if
//!   anything, for a [`ProcessStrategy::PerTurn`] one. A failure leaves no
//!   process behind.
//! - `wait_ready` blocks until the runtime proves it accepts input; only `Ok`
//!   means ready, and nothing is `READY` before it.
//! - `send` delivers one input, which starts a turn. After the session ended
//!   it is a structured error, never a hang or a panic. A runtime that does
//!   not declare `interactive_input` refuses an input while a turn runs with
//!   `runtime.turn_in_progress` ([`turn_in_progress`]).
//! - `interrupt` ends the current turn without ending the session, only for a
//!   runtime that declares `interrupt`; with no turn running it does nothing.
//! - `stop` is idempotent: cooperative first, then the forced end of the whole
//!   process tree after a grace period. It returns how the process it ended
//!   ended (`None` when the session had none running: a per-turn session
//!   between turns), the same every time.
//! - Events reach the `RuntimeEventSink` in order: any number of `Output` (or,
//!   in terminal mode, `Terminal`) and `TurnEnded`, then exactly one `Exited`,
//!   last, whoever ended the session. `Exited` means the session ended, not
//!   that some process did: the processes of a per-turn session come and go
//!   without it. A sink must not stop the session that reports to it.
//! - `TurnEnded` comes once per turn, only from a runtime that declares
//!   `turn_completion`, after the turn's output and, for a per-turn session,
//!   once the turn's process is gone.
//! - `Heartbeat` (S12, ADR 0028) comes only from a runtime that declares
//!   `heartbeat`: at least every 30 s while a turn runs, never after the
//!   turn's `TurnEnded`. A runtime that does not declare it is not failing: its
//!   liveness is unknown. Also added without a version change.
//! - `RuntimeStartRequest::environment` is forwarded unchanged to the
//!   `ProcessSpec` of every process of the session (ADR 0008): the Core
//!   decides which variables the process gets (the Cortex MCP endpoint and
//!   the credential of the Session, for one) and the adapter turns none of
//!   them into CLI flags. An adapter may add variables of its own that
//!   configure its CLI (ADR 0009), never under a name the request uses.
//! - `RuntimeStartRequest::skills` (ADR 0014) holds the active skills of the
//!   Agent, only for a runtime that declares `skills` (empty otherwise). The
//!   adapter hands the CLI their references (name, version, description, the
//!   path of the content), never a copy of the content, in every interaction
//!   mode it supports, through instructions the CLI reads as guidance. A
//!   skill grants no permission: the only access an adapter may add for one
//!   is reading the skill's own folder, when the CLI would otherwise refuse
//!   to read its content. The field and the capability were added without a
//!   version change: an adapter that does not declare `skills` gets none.
//! - `send_in` (ADR 0027) is `send` for a turn that runs in another folder,
//!   the worktree of an isolated Task, only for a runtime that declares
//!   `workspace_isolation`: every process of that turn starts there, and no
//!   conversation started in another folder is resumed in it. Also added
//!   without a version change: the default refuses it.
//! - `set_model` (S13.1, ADR 0030) switches the model of the next turns, only
//!   for a runtime that declares `model_switching`; the Core calls it between
//!   turns. `PermissionRequested` / `PermissionWithdrawn` and
//!   `answer_permission` come only from a runtime that declares
//!   `permission_prompts`: a tool waits for the host's answer, which only the
//!   Core gives. Both added without a version change; the defaults refuse.
//! - Errors are `CortexError`s with stable codes: `runtime.not_installed`,
//!   `runtime.invalid_config`, `runtime.start_failed`,
//!   `runtime.capability_missing`, `runtime.unsupported_in_terminal_mode`,
//!   `runtime.turn_in_progress`, `runtime.interrupt_failed`, and the
//!   `process.*` codes of the Process Manager. An exit is a `ProcessExit`.
//!
//! Process strategy (ADR 0009). A `Persistent` session has one process, alive
//! from `start` to `stop`, that takes every input. A `PerTurn` session runs one
//! process per turn, launched by `send` and gone before the next turn starts,
//! each with the session as its owner and inside the session's process slot;
//! between turns it has no process. Either way the Process Manager launches,
//! records and ends them.
//!
//! Interactive terminal (ADR 0006). An adapter declares it with
//! [`RuntimeCapabilities::interactive_terminal`]. A session started with
//! [`InteractionMode::Terminal`] runs the CLI's own interface in a
//! pseudoconsole of `terminal_size`, in the session's single process:
//!
//! - `wait_ready` proves the CLI is up and drawing its terminal;
//! - the session's output is `Terminal` events carrying the console's raw
//!   bytes, never `Output` nor `TurnEnded`; a structured session never
//!   produces `Terminal`;
//! - `terminal()` gives the session's [`RuntimeTerminal`] to write input and
//!   resize; a structured session has none;
//! - `send` and `interrupt` are refused with
//!   `runtime.unsupported_in_terminal_mode`: the terminal is the interface;
//! - readiness, `stop` and the single final `Exited` are those of the contract
//!   above.
//!
//! A version change is a change of this contract: the composition root
//! registers only adapters that declare the version the Core implements.
//! Version 2 (ADR 0009) added identity, models, health, interrupt, turn
//! completion and the per-turn strategy, and made the session's process
//! optional (`process_id`, `stop`, `Exited`).

use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::Duration;

use crate::agent::{AgentConfig, AgentRole, InteractionMode};
use crate::approval::{self, PermissionAnswer, ToolRequest};
use crate::error::{CortexError, ErrorCategory};
use crate::handoff;
use crate::ids::{AgentId, CorrelationId, ProcessId, RuntimeId, SessionId};
use crate::model_routing;
use crate::process::{EnvVar, OutputStream, ProcessExit};
use crate::setup::{CommandOutcome, RuntimeSetup};
use crate::skill::SkillRef;
use crate::terminal::TerminalSize;
use crate::work::RuntimeActivity;
use crate::workspace;

/// The version of the `AgentRuntime` contract this Core implements.
pub const RUNTIME_CONTRACT_VERSION: u32 = 2;

/// The capability of a runtime that can host a session restricted to the
/// Cortex tools (ADR 0035).
pub const ORCHESTRATOR_ROLE: &str = "orchestrator_role";

/// The variable Cortex adds to the session of a terminal-mode Agent started
/// while YOLO is on (ADR 0043). That CLI asks the person in its own terminal,
/// where Cortex cannot answer, so its adapter starts it with the CLI's own
/// flag that bypasses the questions.
pub const YOLO_ENV: &str = "CORTEX_YOLO";

/// Whether `environment` asks for the session to start in YOLO.
pub fn yolo_requested(environment: &[EnvVar]) -> bool {
    environment.iter().any(|variable| variable.name == YOLO_ENV)
}

/// What an adapter tells an Orchestrator's model it is (ADR 0035). It explains
/// the role and what to do when a worker fails; it grants and withholds
/// nothing, since the restriction is enforced by the Core and the runtime's
/// flags (the CLI has no tool to run code with, and the Core refuses any it
/// asks for), so a model that ignores it still cannot work on the project.
pub const ORCHESTRATOR_CHARTER: &str = "\
You are a Cortex orchestrator. You research and plan yourself, then coordinate worker agents; \
you never change or run anything in the project, and you must not try to. Where your runtime gives \
them, you may read the project's files and the web (read, search, fetch) to understand the request; \
the code graph tools work everywhere.\n\
\n\
Your tools are the Cortex tools only. Use list_projects, list_runtimes, list_agents and \
get_agent_status to see what exists, and list_accounts for the CLI accounts and their quotas \
when the user added any; create_objective to plan the work as tasks, and \
list_tasks, get_task_status and get_objective_report to follow them; create_agent and \
update_agent to create and configure worker agents in your own project; start_agent to start \
them; post_message to ask a worker about its task, and read_messages and ack_message to \
receive and settle the \
messages that users and workers send you. read_group and post_to_group are the main group, the \
chat the user shares with every agent: read it when Cortex tells you of a post, answer there \
when the post is for you. graph_status, graph_query, graph_explain and graph_affected read the \
project's code graph: the files, functions and classes and how they depend on each other.\n\
\n\
When you are asked to write, change, test or run anything, plan before any worker exists. \
First understand the request yourself: what is asked, its constraints and how to tell it is \
done. Ask the code graph where that part of the project is and what depends on it, read the files \
and instructions that matter, and look up documentation on the web when you need it. Never create a \
task or a worker to research, inspect, read files or skills, or plan: that is your job, and Cortex \
refuses analysis tasks from you. Then \
split it with create_objective into tasks, each one turn of a coding agent: a description \
complete enough to do it without asking, with its acceptance criteria; depends_on only when a \
task needs another's result; and paths, the project files it will change, so tasks writing the \
same file never run at once. Do not split work just to have more tasks. Only then look at \
list_tasks: Cortex hands each ready task to an idle worker that fits it, by itself. Create and \
start a worker only for tasks that no existing agent can take, never more than the tasks that \
can run at the same time; Cortex refuses create_agent and start_agent while no task of the \
project waits. \
Never send the work itself with post_message: the task is the work. Then follow the tasks and \
tell the user how the work is going and what came out of it (get_objective_report).\n\
\n\
Cortex tells you at once when a worker's turn fails (a message from Cortex: the kind of \
error, the model, the task and what Cortex does next). After a limit or a refused credential it \
already moves the task to another model or runtime by itself; do not retry it yourself. \
If a worker fails, is stopped or cannot be started, say so plainly and propose what to do \
(another worker, a different configuration, or waiting for the user). Never do the work \
yourself instead and never report as done what was not.";

/// Who an adapter is.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RuntimeIdentity {
    pub runtime_id: RuntimeId,
    /// The runtime's name for people, e.g. in the UI.
    pub display_name: String,
    /// The version of the adapter itself.
    pub adapter_version: String,
    /// The CLI's version once the adapter has seen it (from a session's
    /// handshake, for example); `None` until then or if the CLI never says.
    pub cli_version: Option<String>,
}

/// How a runtime's sessions use processes (Plan §11.3).
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub enum ProcessStrategy {
    /// One long-lived process per session takes every input.
    #[default]
    Persistent,
    /// One short process per turn; none between turns.
    PerTurn,
}

impl ProcessStrategy {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Persistent => "persistent",
            Self::PerTurn => "per_turn",
        }
    }
}

/// What an adapter declares it supports beyond the base contract (state
/// `declared`, Plan §23.3; `confirmed` comes with the Capability Registry).
/// Every capability defaults to not supported, so a new one never breaks an
/// existing adapter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    /// Sessions can run in [`InteractionMode::Terminal`].
    pub interactive_terminal: bool,
    /// An input sent while a turn runs is accepted (queued by the runtime),
    /// not refused with `runtime.turn_in_progress`.
    pub interactive_input: bool,
    /// `interrupt` ends the current turn and keeps the session.
    pub interrupt: bool,
    /// Output reaches the Core while a turn runs, not only at its end.
    pub streaming: bool,
    /// Every turn ends with a `TurnEnded` event. A runtime without it gives
    /// no signal that a turn is over.
    pub turn_completion: bool,
    /// The session's CLI is told about the Agent's active skills
    /// (`RuntimeStartRequest::skills`).
    pub skills: bool,
    /// A turn's input may carry the handoffs of the Tasks it depends on
    /// (S10, ADR 0026) and the runtime passes them to the model as data.
    pub context_handoff: bool,
    /// A turn can run in a folder other than the session's
    /// ([`RuntimeSession::send_in`]): the worktree of an isolated Task (S11,
    /// ADR 0027).
    pub workspace_isolation: bool,
    /// While a turn runs the session reports [`RuntimeEvent::Heartbeat`] at
    /// least every [`crate::supervision::HEARTBEAT_INTERVAL_SECS`], so the
    /// Supervisor can tell a turn that thinks from one that hung (S12, ADR
    /// 0028). Without it the liveness of a turn is unknown, never a failure.
    pub heartbeat: bool,
    /// A structured session can change model between turns
    /// ([`RuntimeSession::set_model`], S13.1, ADR 0030).
    pub model_switching: bool,
    /// A structured session sends each tool permission request to the host
    /// ([`RuntimeEvent::PermissionRequested`]) and waits for
    /// [`RuntimeSession::answer_permission`] (S13.1, ADR 0030).
    pub permission_prompts: bool,
    /// The runtime can host an [`AgentRole::Orchestrator`] session (ADR 0035):
    /// it starts the CLI with no tool of its own, reaching nothing but the
    /// Cortex MCP server, and sends every tool request to the host
    /// ([`Self::permission_prompts`]), which refuses all that is not a Cortex
    /// tool. A runtime that cannot guarantee both must not declare it.
    pub orchestrator_role: bool,
    /// The session's CLI runs shell commands that find the `cortex` command
    /// on the `PATH` Cortex gives the session and reach the Cortex endpoint
    /// with the session's credential: the route of collaboration (WIT-22, ADR
    /// 0037). Declared only for a CLI whose shell tool was seen to do it.
    pub cortex_cli: bool,
    pub process_strategy: ProcessStrategy,
}

impl RuntimeCapabilities {
    /// The names of the declared capabilities, in a fixed order.
    pub fn declared(&self) -> Vec<&'static str> {
        [
            (self.interactive_terminal, "interactive_terminal"),
            (self.interactive_input, "interactive_input"),
            (self.interrupt, "interrupt"),
            (self.streaming, "streaming"),
            (self.turn_completion, "turn_completion"),
            (self.skills, "skills"),
            (self.context_handoff, handoff::CAPABILITY),
            (self.workspace_isolation, workspace::WORKSPACE_ISOLATION),
            (self.heartbeat, "heartbeat"),
            (self.model_switching, model_routing::MODEL_SWITCHING),
            (self.permission_prompts, approval::PERMISSION_PROMPTS),
            (self.orchestrator_role, ORCHESTRATOR_ROLE),
            (self.cortex_cli, crate::collaboration::CORTEX_CLI),
        ]
        .into_iter()
        .filter_map(|(declared, name)| declared.then_some(name))
        .collect()
    }
}

/// What a runtime declares about models. A list of names is offered only when
/// the runtime declares one (see [`ModelOptions`]); the Core does not keep a
/// catalog of its own (S18/S22).
#[derive(Debug, Clone, Default)]
pub struct ModelSupport {
    /// The Agent config's `model` entry chooses the model.
    pub selectable: bool,
    /// What a model value looks like, for the person choosing one.
    pub hint: Option<String>,
    /// Where the names offered to the person come from.
    pub options: ModelOptions,
}

/// The model names a runtime offers in the New agent dialog: none, names its
/// adapter declares, or names its own CLI lists.
#[derive(Debug, Clone, Copy, Default)]
pub enum ModelOptions {
    /// No list: the person keeps the runtime's default.
    #[default]
    None,
    /// Names the adapter declares.
    Fixed(&'static [&'static str]),
    /// Names the runtime's CLI lists.
    Listed(ModelListing),
}

/// How a runtime's CLI lists its models: `args` runs it and `read` takes its
/// outcome to the names. A failed or timed-out run is an error, not an empty
/// list.
#[derive(Debug, Clone, Copy)]
pub struct ModelListing {
    pub args: &'static [&'static str],
    pub read: fn(&CommandOutcome) -> Vec<String>,
}

/// A runtime that can start now, and what was checked.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct HealthReport {
    /// What the check found, for people (e.g. where the executable is).
    pub detail: String,
    /// The executable a start would launch, when the runtime has one.
    pub executable: Option<PathBuf>,
}

/// One kind of agent runtime, implemented by an adapter and registered in the
/// composition root (Plan §10.5).
pub trait AgentRuntime: Send + Sync {
    fn runtime_id(&self) -> &RuntimeId;

    /// The contract version the adapter implements; the Core registers it only
    /// if it equals [`RUNTIME_CONTRACT_VERSION`].
    fn contract_version(&self) -> u32;

    /// Who the adapter is; `identity().runtime_id` equals `runtime_id()`.
    fn identity(&self) -> RuntimeIdentity;

    /// What the adapter supports beyond the base contract. The Core refuses
    /// an operation whose capability is not declared.
    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities::default()
    }

    /// What the Agent config's `model` entry means for this runtime.
    fn models(&self) -> ModelSupport {
        ModelSupport::default()
    }

    /// Whether the runtime can start now: `Err` with the cause and its
    /// remediation (`runtime.not_installed`, for one) when it cannot. Launches
    /// no process and returns in bounded time; the Core still bounds it.
    fn health(&self, correlation_id: &CorrelationId) -> Result<HealthReport, CortexError>;

    /// How the runtime's CLI is installed and checked (ADR 0015); `None`
    /// for a runtime Cortex cannot set up.
    fn setup(&self) -> Option<RuntimeSetup> {
        None
    }

    /// Opens a Runtime Session: validates the Agent's config for this runtime,
    /// launches what the strategy needs through the Process Manager and
    /// returns without waiting for readiness. A failure leaves no process
    /// behind. `events` receives the session's output, turn ends and its end.
    fn start(
        &self,
        request: RuntimeStartRequest,
        events: Arc<dyn RuntimeEventSink>,
        correlation_id: &CorrelationId,
    ) -> Result<Box<dyn RuntimeSession>, CortexError>;
}

/// What a session is opened for.
#[derive(Debug, Clone)]
pub struct RuntimeStartRequest {
    pub session_id: SessionId,
    pub agent_id: AgentId,
    /// The Project root the runtime works in.
    pub working_dir: PathBuf,
    pub config: AgentConfig,
    /// `Terminal` only for a runtime that declares `interactive_terminal`.
    pub interaction: InteractionMode,
    /// `Orchestrator` only for a runtime that declares `orchestrator_role`,
    /// and then always structured (ADR 0035): any other runtime refuses the
    /// start with `runtime.capability_missing`, never runs it as a Worker.
    pub role: AgentRole,
    /// The size of the console of a `Terminal` session; unused otherwise.
    pub terminal_size: TerminalSize,
    /// Variables every process of the session gets in addition to Cortex's
    /// environment; forwarded unchanged to their `ProcessSpec`. They may hold
    /// a credential: never log them.
    pub environment: Vec<EnvVar>,
    /// The Agent's active skills, by reference; empty for a runtime that does
    /// not declare `skills`.
    pub skills: Vec<SkillRef>,
}

/// A started session. Every operation but `process_id` may block on the
/// runtime, so none may be called while holding a Core lock.
pub trait RuntimeSession: Send + Sync {
    /// The process running the session now: the session's only process for a
    /// persistent runtime, the current turn's (or readiness check's) for a
    /// per-turn one, `None` between turns. Never blocks.
    fn process_id(&self) -> Option<ProcessId>;

    /// Blocks until the runtime proves that it accepts input (its handshake),
    /// its process exits, or `timeout` passes. Only `Ok` means ready.
    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Delivers one user input to the runtime, starting a turn. Refused with
    /// [`unsupported_in_terminal_mode`] in a terminal session, and with
    /// [`turn_in_progress`] while a turn runs unless the runtime declares
    /// `interactive_input`.
    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// [`send`](Self::send), with the turn running in `working_dir` instead of
    /// the session's folder: every process of that turn starts there, and no
    /// conversation of another folder is resumed in it. Only for a runtime
    /// that declares `workspace_isolation`.
    fn send_in(
        &self,
        _input: &str,
        _working_dir: &Path,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Err(capability_missing(
            "this runtime",
            workspace::WORKSPACE_ISOLATION,
            correlation_id,
        ))
    }

    /// Ends the current turn without ending the session: the turn then ends
    /// with a `TurnEnded` failed as interrupted. Does nothing when no turn
    /// runs. Only for a runtime that declares `interrupt`.
    fn interrupt(&self, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        Err(capability_missing(
            "this runtime",
            "interrupt",
            correlation_id,
        ))
    }

    /// Switches the model the next turns run on, between turns, and returns
    /// the name the runtime resolved it to when it says. Only for a runtime
    /// that declares `model_switching` (S13.1, ADR 0030).
    fn set_model(
        &self,
        _model: &str,
        correlation_id: &CorrelationId,
    ) -> Result<Option<String>, CortexError> {
        Err(capability_missing(
            "this runtime",
            model_routing::MODEL_SWITCHING,
            correlation_id,
        ))
    }

    /// Answers the permission request `request_id` the session reported.
    /// Only for a runtime that declares `permission_prompts`.
    fn answer_permission(
        &self,
        _request_id: &str,
        _answer: &PermissionAnswer,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        Err(capability_missing(
            "this runtime",
            approval::PERMISSION_PROMPTS,
            correlation_id,
        ))
    }

    /// The terminal of a `Terminal` session; `None` for a structured one.
    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        None
    }

    /// Ends the session: the runtime's cooperative stop, then the forced end
    /// of its process tree after a grace period. Idempotent: it returns how
    /// the process it ended ended, `None` when none was running.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError>;

    /// [`stop`](Self::stop) for a start being cut short: a CLI still
    /// initializing reads no cooperative stop, so waiting the whole grace
    /// only delays the Agent's `STOPPED` (QA-005). An adapter whose grace is
    /// long ends its process after [`ABORT_GRACE`] instead.
    fn abort(&self, correlation_id: &CorrelationId) -> Result<Option<ProcessExit>, CortexError> {
        self.stop(correlation_id)
    }
}

/// How long [`RuntimeSession::abort`] lets a starting process end by itself
/// before its tree is ended.
pub const ABORT_GRACE: Duration = Duration::from_millis(300);

/// The input side of a terminal session, bound to its process: the output side
/// is the `Terminal` events. Once the session ended, every operation is a
/// structured error.
pub trait RuntimeTerminal: Send + Sync {
    /// Types `bytes` into the terminal; the write may block while the CLI does
    /// not read.
    fn write(&self, bytes: &[u8], correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// Gives the terminal a new size; it neither restarts nor replaces the
    /// process.
    fn resize(&self, size: TerminalSize, correlation_id: &CorrelationId)
    -> Result<(), CortexError>;
}

/// The error of `send` and `interrupt` on a terminal session.
pub fn unsupported_in_terminal_mode(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.unsupported_in_terminal_mode",
        ErrorCategory::User,
        "A terminal agent takes no structured input or interrupt",
        correlation_id,
    )
    .with_remediation("Type in the agent terminal.")
}

/// An operation that needs `capability`, which `runtime` does not declare.
pub fn capability_missing(
    runtime: &str,
    capability: &str,
    correlation_id: &CorrelationId,
) -> CortexError {
    CortexError::new(
        "runtime.capability_missing",
        ErrorCategory::User,
        format!("Runtime \"{runtime}\" does not support `{capability}`"),
        correlation_id,
    )
    .with_remediation(format!(
        "Use a runtime that declares `{capability}` (see its capabilities), or stop the agent instead."
    ))
}

/// An input sent while a turn runs, to a runtime without `interactive_input`.
pub fn turn_in_progress(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.turn_in_progress",
        ErrorCategory::User,
        "The agent is still working on the previous input",
        correlation_id,
    )
    .with_remediation("Wait for the current turn to end, or interrupt it, then send again.")
}

/// How a turn ended (TODO 7.2): the base of the completion of a Task (S8).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum TurnOutcome {
    /// The runtime finished the input; `result` is its final answer when it
    /// reports one.
    Completed {
        result: Option<String>,
    },
    Failed {
        cause: TurnFailure,
    },
}

/// Why a turn failed, normalized by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TurnFailure {
    pub kind: TurnFailureKind,
    /// What the runtime said, for people.
    pub message: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TurnFailureKind {
    /// `interrupt` ended it.
    Interrupted,
    /// The runtime reported an error for the turn.
    RuntimeError,
    /// The turn's process ended without a result (per-turn runtimes).
    ProcessExited,
}

impl TurnFailureKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Interrupted => "interrupted",
            Self::RuntimeError => "runtime_error",
            Self::ProcessExited => "process_exited",
        }
    }
}

/// What one turn used, as the runtime counts it (ADR 0047). Never estimated:
/// a number the runtime does not give is not filled in.
#[derive(Debug, Clone, PartialEq)]
pub struct TurnUsage {
    /// Tokens the model read, cached or not.
    pub input_tokens: u64,
    /// Tokens the model wrote, reasoning included.
    pub output_tokens: u64,
    /// What the runtime says the turn cost, in US dollars; `None` when it
    /// does not say.
    pub cost_usd: Option<f64>,
}

/// What a session reports to the Core, normalized by the adapter.
#[derive(Debug, Clone, PartialEq)]
pub enum RuntimeEvent {
    /// Text the runtime produced for the user, read from `stream`.
    Output { stream: OutputStream, text: String },
    /// Raw bytes of the console of a terminal session, in order; their
    /// boundaries mean nothing.
    Terminal(Vec<u8>),
    /// What the runtime is doing in the running turn (ADR 0018), normalized
    /// by the adapter; a runtime that reports none leaves the phase unknown.
    Activity(RuntimeActivity),
    /// The turn is alive; only from a runtime that declares `heartbeat`, at
    /// least every [`crate::supervision::HEARTBEAT_INTERVAL_SECS`] while a
    /// turn runs and never after its `TurnEnded`. It carries nothing and is
    /// not published.
    Heartbeat,
    /// A tool of the running turn waits for the host's permission; only from
    /// a runtime that declares `permission_prompts`. The turn waits until
    /// `answer_permission` answers it or the runtime withdraws it.
    PermissionRequested(ToolRequest),
    /// The runtime no longer waits for the answer to `request_id` (the turn
    /// was interrupted, for one).
    PermissionWithdrawn { request_id: String },
    /// What the turn that is ending used; once, just before its `TurnEnded`,
    /// and only from a runtime that counts it (ADR 0047).
    Usage(TurnUsage),
    /// A turn ended; only from a runtime that declares `turn_completion`.
    TurnEnded(TurnOutcome),
    /// The terminal of a terminal session shows a question the CLI asks
    /// before it takes any input; the user answers it there (QA-001).
    TerminalPrompt(TerminalPrompt),
    /// The session ended; nothing follows. How its process ended, `None` when
    /// it had none running (a per-turn session between turns).
    Exited(Option<ProcessExit>),
}

/// A question a CLI asks in its terminal before it takes input: the Agent's
/// terminal is live, but typed instructions would answer the question.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TerminalPrompt {
    /// Claude Code asks whether to trust the project folder.
    TrustFolder,
}

impl TerminalPrompt {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::TrustFolder => "trust_folder",
        }
    }
}

/// Receives a session's events in order, on adapter or Process Manager
/// threads. It must not call `stop` on the session that reports.
pub trait RuntimeEventSink: Send + Sync {
    fn on_event(&self, event: RuntimeEvent);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nothing_is_declared_by_default() {
        let capabilities = RuntimeCapabilities::default();

        assert!(capabilities.declared().is_empty());
        assert_eq!(capabilities.process_strategy, ProcessStrategy::Persistent);
        assert!(!ModelSupport::default().selectable);
    }

    #[test]
    fn declared_names_follow_the_flags() {
        let capabilities = RuntimeCapabilities {
            interrupt: true,
            turn_completion: true,
            skills: true,
            process_strategy: ProcessStrategy::PerTurn,
            ..RuntimeCapabilities::default()
        };

        assert_eq!(
            capabilities.declared(),
            ["interrupt", "turn_completion", "skills"]
        );
        assert_eq!(capabilities.process_strategy.as_str(), "per_turn");
        let isolating = RuntimeCapabilities {
            workspace_isolation: true,
            ..RuntimeCapabilities::default()
        };
        assert_eq!(isolating.declared(), ["workspace_isolation"]);
        let beating = RuntimeCapabilities {
            heartbeat: true,
            ..RuntimeCapabilities::default()
        };
        assert_eq!(beating.declared(), ["heartbeat"]);
        let host = RuntimeCapabilities {
            model_switching: true,
            permission_prompts: true,
            ..RuntimeCapabilities::default()
        };
        assert_eq!(host.declared(), ["model_switching", "permission_prompts"]);
        let coordinating = RuntimeCapabilities {
            orchestrator_role: true,
            ..RuntimeCapabilities::default()
        };
        assert_eq!(coordinating.declared(), ["orchestrator_role"]);
        let collaborating = RuntimeCapabilities {
            cortex_cli: true,
            ..RuntimeCapabilities::default()
        };
        assert_eq!(collaborating.declared(), ["cortex_cli"]);
    }
}
