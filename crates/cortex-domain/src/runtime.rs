//! Contract between the Core and an agent runtime (Plan §10.3), in its
//! minimal V1.0 form, version [`RUNTIME_CONTRACT_VERSION`]. Everything
//! specific to a CLI (executable, flags, protocol, output format) lives only in
//! the adapter that implements it; the Core sees sessions, readiness and
//! normalized events, never raw CLI output.
//!
//! This is the extension point for new adapters (S7): implement
//! [`AgentRuntime`] and [`RuntimeSession`] without any change to the Core, and
//! prove it with the reusable suite `testing::runtime_contract`. The contract:
//!
//! - `start` validates the Agent's config, launches the runtime through the
//!   `ProcessPort` and returns once the process exists. A failure leaves no
//!   process behind.
//! - `wait_ready` blocks until the runtime proves it accepts input; only `Ok`
//!   means ready, and nothing is `READY` before it.
//! - `send` delivers one input; after the session ended it is a structured
//!   error, never a hang or a panic.
//! - `stop` is idempotent: cooperative first, then the forced end of the whole
//!   process tree after a grace period, returning how the process ended. The
//!   same exit is returned every time.
//! - Events reach the `RuntimeEventSink` in order: any number of `Output` (or,
//!   in terminal mode, `Terminal`), then exactly one `Exited`, last, whoever
//!   ended the process. A sink must not stop the session that reports to it.
//! - Every CLI string (executable, flags, protocol) stays in the adapter.
//! - `RuntimeStartRequest::environment` is forwarded unchanged to the
//!   `ProcessSpec` of the runtime's process (ADR 0008): the Core decides which
//!   variables the process gets (the Cortex MCP endpoint and the credential of
//!   the Session, for one), the adapter adds none of its own for them and
//!   turns none into CLI flags. A request without variables adds nothing.
//!
//! Interactive terminal (ADR 0006), an additive capability that keeps the
//! contract at version 1. An adapter declares it with
//! [`RuntimeCapabilities::interactive_terminal`]; the default is not
//! supported. A session started with [`InteractionMode::Terminal`] runs the
//! CLI's own interface in a pseudoconsole of `terminal_size`, in the same
//! single process a structured session has:
//!
//! - `wait_ready` proves the CLI is up and drawing its terminal;
//! - the session's output is `Terminal` events carrying the console's raw
//!   bytes, never `Output`; a structured session never produces `Terminal`;
//! - `terminal()` gives the session's [`RuntimeTerminal`] to write input and
//!   resize; a structured session has none;
//! - `send` is refused with `runtime.unsupported_in_terminal_mode`: the
//!   terminal is the interface;
//! - readiness, `stop` and the single final `Exited` are those of the contract
//!   above.
//!
//! A version change is a change of this contract: the composition root
//! registers only adapters that declare the version the Core implements.
//! `health` is not part of version 1: nothing consumes it before S7 (7.5).

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::agent::{AgentConfig, InteractionMode};
use crate::error::{CortexError, ErrorCategory};
use crate::ids::{AgentId, CorrelationId, ProcessId, RuntimeId, SessionId};
use crate::process::{EnvVar, OutputStream, ProcessExit};
use crate::terminal::TerminalSize;

/// The version of the `AgentRuntime` contract this Core implements.
pub const RUNTIME_CONTRACT_VERSION: u32 = 1;

/// What an adapter can do beyond the base contract. Every capability defaults
/// to not supported, so a new one never breaks an existing adapter.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct RuntimeCapabilities {
    /// Sessions can run in [`InteractionMode::Terminal`].
    pub interactive_terminal: bool,
}

/// One kind of agent runtime, implemented by an adapter and registered in the
/// composition root (Plan §10.5).
pub trait AgentRuntime: Send + Sync {
    fn runtime_id(&self) -> &RuntimeId;

    /// The contract version the adapter implements; the Core registers it only
    /// if it equals [`RUNTIME_CONTRACT_VERSION`].
    fn contract_version(&self) -> u32;

    /// What the adapter supports beyond the base contract; the Core refuses
    /// to create or start an Agent whose mode needs a capability it lacks.
    fn capabilities(&self) -> RuntimeCapabilities {
        RuntimeCapabilities::default()
    }

    /// Opens a Runtime Session: validates the Agent's config for this runtime,
    /// launches the runtime through the Process Manager and returns once its
    /// process exists, without waiting for readiness. A failure leaves no
    /// process behind. `events` receives the session's output and the exit of
    /// its process.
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
    /// The size of the console of a `Terminal` session; unused otherwise.
    pub terminal_size: TerminalSize,
    /// Variables the runtime's process gets in addition to Cortex's
    /// environment; forwarded unchanged to its `ProcessSpec`. They may hold a
    /// credential: never log them.
    pub environment: Vec<EnvVar>,
}

/// A started session. Every operation may block on the runtime, so none may
/// be called while holding a Core lock.
pub trait RuntimeSession: Send + Sync {
    /// The session's main process; a session has at most one (Plan §4.1).
    fn process_id(&self) -> &ProcessId;

    /// Blocks until the runtime proves that it accepts input (its handshake),
    /// its process exits, or `timeout` passes. Only `Ok` means ready.
    fn wait_ready(
        &self,
        timeout: Duration,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError>;

    /// Delivers one user input to the runtime. Refused with
    /// [`unsupported_in_terminal_mode`] in a terminal session.
    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// The terminal of a `Terminal` session; `None` for a structured one.
    fn terminal(&self) -> Option<&dyn RuntimeTerminal> {
        None
    }

    /// Ends the session: the runtime's cooperative stop, then the forced end
    /// of its process tree after a grace period. Idempotent: it returns how
    /// the process ended.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<ProcessExit, CortexError>;
}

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

/// The error of `send` on a terminal session.
pub fn unsupported_in_terminal_mode(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "runtime.unsupported_in_terminal_mode",
        ErrorCategory::User,
        "A terminal agent takes no structured input",
        correlation_id,
    )
    .with_remediation("Type in the agent terminal.")
}

/// What a session reports to the Core, normalized by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeEvent {
    /// Text the runtime produced for the user, read from `stream`.
    Output { stream: OutputStream, text: String },
    /// Raw bytes of the console of a terminal session, in order; their
    /// boundaries mean nothing.
    Terminal(Vec<u8>),
    /// The session's main process ended; nothing follows.
    Exited(ProcessExit),
}

/// Receives a session's events in order, on adapter or Process Manager
/// threads. It must not call `stop` on the session that reports.
pub trait RuntimeEventSink: Send + Sync {
    fn on_event(&self, event: RuntimeEvent);
}
