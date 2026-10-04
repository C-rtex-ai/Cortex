//! IPC types of ADR 0004 §"Contrato IPC". They are built from the public
//! accessors of the Application types, never from the Domain's persistence
//! serialization, so the wire format does not follow `agents.json`.

use std::collections::BTreeMap;
use std::error::Error;

use cortex_application::{
    Agent, AgentFailure, CortexError, ErrorCategory, Event, OutputLine, OutputSlice, Project,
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

    use cortex_application::AgentId;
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
