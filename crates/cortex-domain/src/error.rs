use std::error::Error as StdError;
use std::fmt;

use crate::ids::CorrelationId;

/// Who has to act on an error (Plan §7.3, §45.3).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ErrorCategory {
    /// Invalid input or configuration the user can correct.
    User,
    /// Failure of the OS, the filesystem or an external integration.
    Integration,
    /// Defect or violated invariant inside Cortex.
    Internal,
}

type ErrorCause = Box<dyn StdError + Send + Sync + 'static>;

/// Structured error `{code, category, message, cause?, remediation?, correlation_id}`
/// shared by every layer and surface. `code` is stable and machine-readable;
/// `message` and `remediation` are for operators and never contain secrets.
/// The original cause is preserved and exposed through [`StdError::source`].
#[derive(Debug)]
pub struct CortexError {
    code: &'static str,
    category: ErrorCategory,
    message: String,
    remediation: Option<String>,
    correlation_id: CorrelationId,
    cause: Option<ErrorCause>,
}

impl CortexError {
    pub fn new(
        code: &'static str,
        category: ErrorCategory,
        message: impl Into<String>,
        correlation_id: &CorrelationId,
    ) -> Self {
        Self {
            code,
            category,
            message: message.into(),
            remediation: None,
            correlation_id: correlation_id.clone(),
            cause: None,
        }
    }

    pub fn with_remediation(mut self, remediation: impl Into<String>) -> Self {
        self.remediation = Some(remediation.into());
        self
    }

    pub fn with_cause(mut self, cause: impl Into<ErrorCause>) -> Self {
        self.cause = Some(cause.into());
        self
    }

    pub fn code(&self) -> &'static str {
        self.code
    }

    pub fn category(&self) -> ErrorCategory {
        self.category
    }

    pub fn message(&self) -> &str {
        &self.message
    }

    pub fn remediation(&self) -> Option<&str> {
        self.remediation.as_deref()
    }

    pub fn correlation_id(&self) -> &CorrelationId {
        &self.correlation_id
    }
}

impl fmt::Display for CortexError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} [{}]", self.message, self.code)
    }
}

impl StdError for CortexError {
    fn source(&self) -> Option<&(dyn StdError + 'static)> {
        self.cause
            .as_deref()
            .map(|cause| cause as &(dyn StdError + 'static))
    }
}

/// A state machine refused a transition (Plan §9.8); the machine keeps its
/// current state.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct InvalidStateTransition {
    pub machine: &'static str,
    pub from: &'static str,
    pub to: &'static str,
}

impl InvalidStateTransition {
    pub const CODE: &'static str = "state.invalid_transition";

    /// Structured error for a transition requested by Cortex itself, i.e. a
    /// defect. The transition is kept as the cause.
    pub fn into_internal_error(self, correlation_id: &CorrelationId) -> CortexError {
        CortexError::new(
            Self::CODE,
            ErrorCategory::Internal,
            self.to_string(),
            correlation_id,
        )
        .with_cause(self)
    }
}

impl fmt::Display for InvalidStateTransition {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(
            f,
            "invalid {} transition {} -> {}",
            self.machine, self.from, self.to
        )
    }
}

impl StdError for InvalidStateTransition {}

#[cfg(test)]
mod tests {
    use std::io;

    use super::*;
    use crate::ports::IdPort;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-1".to_owned()
        }
    }

    fn correlation_id() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    #[test]
    fn preserves_the_original_cause() {
        let io_error = io::Error::new(io::ErrorKind::PermissionDenied, "access is denied");
        let error = CortexError::new(
            "filesystem.write_failed",
            ErrorCategory::Integration,
            "Could not write config.json",
            &correlation_id(),
        )
        .with_cause(io_error);

        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<io::Error>())
            .expect("io::Error cause is preserved");
        assert_eq!(cause.kind(), io::ErrorKind::PermissionDenied);
        assert_eq!(cause.to_string(), "access is denied");
    }

    #[test]
    fn preserves_causes_across_wrapped_errors() {
        let inner = CortexError::new(
            "storage.corrupt_record",
            ErrorCategory::Integration,
            "record is not valid JSON",
            &correlation_id(),
        )
        .with_cause(io::Error::other("root cause"));
        let outer = CortexError::new(
            "config.invalid",
            ErrorCategory::User,
            "configuration is invalid",
            &correlation_id(),
        )
        .with_remediation("fix the file")
        .with_cause(inner);

        let inner = outer
            .source()
            .and_then(|source| source.downcast_ref::<CortexError>())
            .expect("wrapped CortexError is preserved");
        assert_eq!(inner.code(), "storage.corrupt_record");
        assert_eq!(
            inner.source().map(ToString::to_string).as_deref(),
            Some("root cause")
        );
        assert_eq!(outer.remediation(), Some("fix the file"));
        assert_eq!(outer.correlation_id().as_str(), "corr-1");
        assert_eq!(
            outer.to_string(),
            "configuration is invalid [config.invalid]"
        );
    }

    #[test]
    fn invalid_transition_keeps_machine_states_and_cause() {
        let transition = InvalidStateTransition {
            machine: "core_lifecycle",
            from: "STOPPED",
            to: "READY",
        };
        let error = transition.clone().into_internal_error(&correlation_id());

        assert_eq!(error.code(), InvalidStateTransition::CODE);
        assert_eq!(error.category(), ErrorCategory::Internal);
        assert_eq!(
            error.message(),
            "invalid core_lifecycle transition STOPPED -> READY"
        );
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<InvalidStateTransition>())
            .expect("transition is the cause");
        assert_eq!(cause, &transition);
    }
}
