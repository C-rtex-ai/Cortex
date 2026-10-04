//! Contract between the Core and an agent runtime (Plan §10.3), in its
//! minimal V1.0 form. Everything specific to a CLI (executable, flags,
//! protocol, output format) lives only in the adapter that implements it; the
//! Core sees sessions, readiness and normalized events, never raw CLI output.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

use crate::agent::AgentConfig;
use crate::error::CortexError;
use crate::ids::{AgentId, CorrelationId, ProcessId, RuntimeId, SessionId};
use crate::process::{OutputStream, ProcessExit};

/// One kind of agent runtime, implemented by an adapter and registered in the
/// composition root (Plan §10.5).
pub trait AgentRuntime: Send + Sync {
    fn runtime_id(&self) -> &RuntimeId;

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

    /// Delivers one user input to the runtime.
    fn send(&self, input: &str, correlation_id: &CorrelationId) -> Result<(), CortexError>;

    /// Ends the session: the runtime's cooperative stop, then the forced end
    /// of its process tree after a grace period. Idempotent: it returns how
    /// the process ended.
    fn stop(&self, correlation_id: &CorrelationId) -> Result<ProcessExit, CortexError>;
}

/// What a session reports to the Core, normalized by the adapter.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum RuntimeEvent {
    /// Text the runtime produced for the user, read from `stream`.
    Output { stream: OutputStream, text: String },
    /// The session's main process ended; nothing follows.
    Exited(ProcessExit),
}

/// Receives a session's events in order, on adapter or Process Manager
/// threads. It must not call `stop` on the session that reports.
pub trait RuntimeEventSink: Send + Sync {
    fn on_event(&self, event: RuntimeEvent);
}
