//! IPC types of ADR 0004 §"Contrato IPC". They are built from the public
//! accessors of the Application types, never from the Domain's persistence
//! serialization, so the wire format does not follow `agents.json`.

use std::collections::BTreeMap;
use std::error::Error;

use cortex_application::{
    Agent, AgentFailure, CortexError, ErrorCategory, Event, InteractionMode, OutputLine,
    OutputSlice, ProcessSnapshot, Project, RuntimeView, TerminalInfo, TerminalSlice,
};
use serde::Serialize;
use serde_json::Value;

/// A type instead of a string so `ErrorDto` stays under Clippy's limit for an
/// `Err` variant (every command returns it).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "lowercase")]
pub enum ErrorCategoryDto {
    User,
    Integration,
    Internal,
}

#[derive(Debug, Clone, Serialize)]
pub struct ErrorDto {
    pub code: &'static str,
    pub category: ErrorCategoryDto,
    pub message: String,
    pub remediation: Option<String>,
    /// The `source` chain of the error, outermost cause first.
    pub causes: Vec<String>,
    pub correlation_id: String,
}

impl ErrorDto {
    /// A blocking task that did not finish (it panicked, or the async runtime
    /// was shutting down). The failure happened before the Core could hand
    /// back an error, so there is no correlation id to report.
    pub fn task_failed(error: &tauri::Error) -> Self {
        Self {
            code: "ipc.task_failed",
            category: ErrorCategoryDto::Internal,
            message: format!("The command did not finish: {error}"),
            remediation: None,
            causes: Vec::new(),
            correlation_id: String::new(),
        }
    }
}

impl From<&CortexError> for ErrorDto {
    fn from(error: &CortexError) -> Self {
        let mut causes = Vec::new();
        let mut cause = error.source();
        while let Some(current) = cause {
            causes.push(current.to_string());
            cause = current.source();
        }
        Self {
            code: error.code(),
            category: match error.category() {
                ErrorCategory::User => ErrorCategoryDto::User,
                ErrorCategory::Integration => ErrorCategoryDto::Integration,
                ErrorCategory::Internal => ErrorCategoryDto::Internal,
            },
            message: error.message().to_owned(),
            remediation: error.remediation().map(str::to_owned),
            causes,
            correlation_id: error.correlation_id().to_string(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct CoreStatusDto {
    pub version: &'static str,
    /// `None` when the Core did not start.
    pub phase: Option<&'static str>,
    pub startup_error: Option<ErrorDto>,
    /// The Core's data directory (the WORKSPACE of the sidebar); `None` when
    /// the Core did not start.
    pub data_dir: Option<String>,
    /// `data_dir` with the user's home directory written as `~`, for display.
    pub data_dir_display: Option<String>,
}

#[derive(Debug, Serialize)]
pub struct ProjectDto {
    pub project_id: String,
    pub name: String,
    pub root_path: String,
    pub created_at: String,
}

impl From<&Project> for ProjectDto {
    fn from(project: &Project) -> Self {
        Self {
            project_id: project.project_id().to_string(),
            name: project.name().to_string(),
            root_path: project.root_path().to_string_lossy().into_owned(),
            created_at: project.created_at().to_rfc3339(),
        }
    }
}

/// A registered runtime (ADR 0009): what the UI shows for it and what it
/// declares. `health` is the last known state, `unknown` until checked.
#[derive(Debug, Serialize)]
pub struct RuntimeDto {
    pub runtime_id: String,
    pub display_name: String,
    pub model_hint: Option<String>,
    pub capabilities: Vec<&'static str>,
    pub health: &'static str,
}

impl From<&RuntimeView> for RuntimeDto {
    fn from(view: &RuntimeView) -> Self {
        Self {
            runtime_id: view.runtime_id.clone(),
            display_name: view.display_name.clone(),
            model_hint: view.model_hint.clone(),
            capabilities: view.capabilities.clone(),
            health: view.health.state.as_str(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AgentFailureDto {
    pub code: String,
    pub message: String,
}

impl From<&AgentFailure> for AgentFailureDto {
    fn from(failure: &AgentFailure) -> Self {
        Self {
            code: failure.code().to_owned(),
            message: failure.message().to_owned(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct AgentDto {
    pub agent_id: String,
    pub display_name: String,
    pub project_id: String,
    pub runtime_id: String,
    pub config: BTreeMap<String, String>,
    /// `structured` or `terminal` (ADR 0006).
    pub interaction: &'static str,
    pub state: &'static str,
    pub created_at: String,
    pub updated_at: String,
    pub last_failure: Option<AgentFailureDto>,
}

impl From<&Agent> for AgentDto {
    fn from(agent: &Agent) -> Self {
        Self {
            agent_id: agent.agent_id().to_string(),
            display_name: agent.display_name().to_string(),
            project_id: agent.project_id().to_string(),
            runtime_id: agent.runtime_id().to_string(),
            config: agent
                .config()
                .iter()
                .map(|(key, value)| (key.to_owned(), value.to_owned()))
                .collect(),
            interaction: match agent.interaction() {
                InteractionMode::Structured => "structured",
                InteractionMode::Terminal => "terminal",
            },
            state: agent.state().as_str(),
            created_at: agent.created_at().to_rfc3339(),
            updated_at: agent.updated_at().to_rfc3339(),
            last_failure: agent.last_failure().map(AgentFailureDto::from),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OutputLineDto {
    pub seq: u64,
    pub stream: &'static str,
    pub text: String,
}

impl From<&OutputLine> for OutputLineDto {
    fn from(line: &OutputLine) -> Self {
        Self {
            seq: line.seq,
            stream: line.stream.as_str(),
            text: line.text.clone(),
        }
    }
}

#[derive(Debug, Serialize)]
pub struct OutputSliceDto {
    pub lines: Vec<OutputLineDto>,
    pub dropped: u64,
}

impl From<&OutputSlice> for OutputSliceDto {
    fn from(slice: &OutputSlice) -> Self {
        Self {
            lines: slice.lines.iter().map(OutputLineDto::from).collect(),
            dropped: slice.dropped,
        }
    }
}

/// The terminal session an Agent offers the UI (ADR 0006).
#[derive(Debug, Serialize)]
pub struct TerminalInfoDto {
    pub session_id: String,
    pub cols: u16,
    pub rows: u16,
}

impl From<&TerminalInfo> for TerminalInfoDto {
    fn from(info: &TerminalInfo) -> Self {
        Self {
            session_id: info.session_id.to_string(),
            cols: info.size.cols(),
            rows: info.size.rows(),
        }
    }
}

/// Raw console bytes cannot travel as JSON text (a VT sequence or a UTF-8
/// character can be cut at a slice boundary), so `data` is their base64.
#[derive(Debug, Serialize)]
pub struct TerminalSliceDto {
    pub data: String,
    pub next: u64,
    pub dropped: u64,
    pub ended: bool,
}

impl From<&TerminalSlice> for TerminalSliceDto {
    fn from(slice: &TerminalSlice) -> Self {
        Self {
            data: base64(&slice.data),
            next: slice.next,
            dropped: slice.dropped,
            ended: slice.ended,
        }
    }
}

/// RFC 4648 base64 with padding. It is the only place the host needs it, so a
/// dependency would cost more than these lines.
fn base64(bytes: &[u8]) -> String {
    const ALPHABET: &[u8; 64] = b"ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefghijklmnopqrstuvwxyz0123456789+/";
    let mut text = String::with_capacity(bytes.len().div_ceil(3) * 4);
    for chunk in bytes.chunks(3) {
        let group = chunk.iter().enumerate().fold(0u32, |group, (index, byte)| {
            group | (u32::from(*byte) << (16 - 8 * index))
        });
        for index in 0..4 {
            // A chunk of n bytes fills n + 1 sextets; the rest is padding.
            text.push(if index <= chunk.len() {
                char::from(ALPHABET[((group >> (18 - 6 * index)) & 0x3F) as usize])
            } else {
                '='
            });
        }
    }
    text
}

#[derive(Debug, Serialize)]
pub struct ProcessOwnerDto {
    pub agent_id: String,
    pub session_id: String,
}

/// A live process of the Process Manager (ADR 0005). Every Process belongs to
/// a runtime Session (Plan §12.4), so `kind` has one value for now. Memory is
/// not measured (S16/S24): `memory_bytes` is always `null`, never an estimate.
#[derive(Debug, Serialize)]
pub struct ProcessDto {
    pub process_id: String,
    pub pid: u32,
    pub parent_pid: u32,
    pub command: String,
    pub owner: ProcessOwnerDto,
    pub kind: &'static str,
    pub state: &'static str,
    pub started_at: String,
    pub memory_bytes: Option<u64>,
}

impl From<&ProcessSnapshot> for ProcessDto {
    fn from(process: &ProcessSnapshot) -> Self {
        Self {
            process_id: process.process_id.to_string(),
            pid: process.pid,
            parent_pid: process.parent_pid,
            command: process.command.clone(),
            owner: ProcessOwnerDto {
                agent_id: process.owner.agent_id.to_string(),
                session_id: process.owner.session_id.to_string(),
            },
            kind: "runtime",
            state: process.state.as_str(),
            started_at: process.started_at.to_rfc3339(),
            memory_bytes: None,
        }
    }
}

/// `Clone` because Tauri's `emit` requires it.
#[derive(Debug, Clone, Serialize)]
pub struct CortexEventDto {
    pub event_type: &'static str,
    pub timestamp: String,
    pub correlation_id: String,
    pub payload: Value,
}

impl From<&Event> for CortexEventDto {
    fn from(event: &Event) -> Self {
        Self {
            event_type: event.event_type,
            timestamp: event.timestamp.to_rfc3339(),
            correlation_id: event.correlation_id.to_string(),
            payload: event.payload.clone(),
        }
    }
}

#[cfg(test)]
mod tests {
    use std::fmt;

    use cortex_application::{
        AgentId, ProcessId, ProcessOwner, ProcessSnapshot, ProcessState, SessionId, Timestamp,
    };
    use serde_json::json;

    use super::*;
    use crate::test_support::Harness;

    /// One link of an error chain, like the causes a failing adapter wraps.
    #[derive(Debug)]
    struct Layer {
        text: &'static str,
        source: Option<Box<dyn Error + Send + Sync>>,
    }

    impl fmt::Display for Layer {
        fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
            f.write_str(self.text)
        }
    }

    impl Error for Layer {
        fn source(&self) -> Option<&(dyn Error + 'static)> {
            self.source
                .as_deref()
                .map(|source| source as &(dyn Error + 'static))
        }
    }

    /// The JSON the UI receives is the contract of ADR 0004/0005, not the Domain's
    /// own shape: the owner is nested, `kind` is `runtime` and memory is `null`.
    #[test]
    fn a_process_serializes_as_the_adr_contract() {
        let snapshot = ProcessSnapshot {
            process_id: ProcessId::from_string("process-1"),
            pid: 4242,
            parent_pid: 100,
            command: "claude.exe -p".to_owned(),
            owner: ProcessOwner {
                session_id: SessionId::from_string("session-1"),
                agent_id: AgentId::from_string("agent-1"),
            },
            state: ProcessState::Running,
            started_at: Timestamp::from_unix_millis(1_000),
        };

        let dto = ProcessDto::from(&snapshot);

        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            json!({
                "process_id": "process-1",
                "pid": 4242,
                "parent_pid": 100,
                "command": "claude.exe -p",
                "owner": {"agent_id": "agent-1", "session_id": "session-1"},
                "kind": "runtime",
                "state": "RUNNING",
                "started_at": "1970-01-01T00:00:01.000Z",
                "memory_bytes": null,
            })
        );
    }

    /// The RFC 4648 test vectors, plus bytes that are not text.
    #[test]
    fn terminal_bytes_travel_as_base64() {
        for (bytes, text) in [
            (&b""[..], ""),
            (b"f", "Zg=="),
            (b"fo", "Zm8="),
            (b"foo", "Zm9v"),
            (b"foob", "Zm9vYg=="),
            (b"fooba", "Zm9vYmE="),
            (b"foobar", "Zm9vYmFy"),
            (&[0x00, 0xFF, 0xFE, 0x1B, 0x5B], "AP/+G1s="),
        ] {
            assert_eq!(base64(bytes), text);
        }
    }

    #[test]
    fn a_terminal_slice_serializes_as_the_adr_contract() {
        let slice = TerminalSlice {
            data: vec![0xE2, 0x82, 0x1B, b'['],
            next: 41,
            dropped: 3,
            ended: true,
        };

        assert_eq!(
            serde_json::to_value(TerminalSliceDto::from(&slice)).unwrap(),
            json!({"data": "4oIbWw==", "next": 41, "dropped": 3, "ended": true})
        );
    }

    #[test]
    fn an_error_keeps_its_fields_and_the_whole_chain_of_causes() {
        // The host cannot build a correlation id (that is Domain), so it
        // borrows the one of a real error.
        let harness = Harness::start();
        let real = harness
            .api()
            .get_agent(&AgentId::from_string("missing"))
            .unwrap_err();
        let error = CortexError::new(
            "storage.write_failed",
            ErrorCategory::Integration,
            "The record could not be saved",
            real.correlation_id(),
        )
        .with_remediation("Free some disk space.")
        .with_cause(Layer {
            text: "write failed",
            source: Some(Box::new(Layer {
                text: "disk full",
                source: None,
            })),
        });

        let dto = ErrorDto::from(&error);

        assert_eq!(
            serde_json::to_value(&dto).unwrap(),
            json!({
                "code": "storage.write_failed",
                "category": "integration",
                "message": "The record could not be saved",
                "remediation": "Free some disk space.",
                "causes": ["write failed", "disk full"],
                "correlation_id": real.correlation_id().to_string(),
            })
        );
    }
}
