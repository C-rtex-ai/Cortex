use std::fmt;

use serde::{Deserialize, Serialize};

use crate::error::{CortexError, ErrorCategory};
use crate::ports::IdPort;

/// Identifier shared by every log record, error and (later) event produced by
/// one operation, so the operation can be reconstructed (Plan §18.8).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct CorrelationId(String);

impl CorrelationId {
    pub fn generate(ids: &dyn IdPort) -> Self {
        Self(ids.new_id())
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl fmt::Display for CorrelationId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

/// Defines an identifier that is opaque to the Core: it comes from `IdPort` or
/// from persistence/a surface, is never inspected, and an unknown one simply
/// "is not found".
macro_rules! opaque_id {
    ($(#[$meta:meta])* $name:ident) => {
        $(#[$meta])*
        #[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
        #[serde(transparent)]
        pub struct $name(String);

        impl $name {
            pub fn generate(ids: &dyn IdPort) -> Self {
                Self(ids.new_id())
            }

            pub fn from_string(raw: impl Into<String>) -> Self {
                Self(raw.into())
            }

            pub fn as_str(&self) -> &str {
                &self.0
            }
        }

        impl fmt::Display for $name {
            fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
                f.write_str(&self.0)
            }
        }
    };
}

opaque_id!(
    /// Stable identifier of a Project.
    ProjectId
);
opaque_id!(
    /// Stable identifier of an Agent; it survives renames and restarts.
    AgentId
);
opaque_id!(
    /// Unique identifier of one published event.
    EventId
);
opaque_id!(
    /// Identifier of one Runtime Session (Plan §4.1); every start opens a new one.
    SessionId
);
opaque_id!(
    /// Cortex identifier of one launched OS process; never its PID (I-A12).
    ProcessId
);
opaque_id!(
    /// Stable identifier of an Objective: the user's goal and its Tasks (S8).
    ObjectiveId
);
opaque_id!(
    /// Stable identifier of a conversation with the orchestrator: the chat an
    /// Objective was given in (the history of the Orchestrator panel).
    ConversationId
);
opaque_id!(
    /// Stable identifier of a Task (Plan §15.1).
    TaskId
);
opaque_id!(
    /// Identifier of one attempt of a Task, with the fields of an Execution
    /// (Plan §15.2); the S19 Execution keeps it.
    ExecutionId
);
opaque_id!(
    /// Identifier of one recorded Router decision (Plan §22.5): the
    /// `routing_decision_ref` of the attempt it started.
    RoutingDecisionId
);
opaque_id!(
    /// Identifier of one message of the Message Bus (S09, ADR 0025).
    MessageId
);
opaque_id!(
    /// Identifier of one revision of a plan proposal (S14, ADR 0031).
    ProposalId
);
opaque_id!(
    /// Identifier of one delegation of a Task from an Agent to another
    /// (WIT-22, ADR 0037).
    DelegationId
);

const RUNTIME_ID_RULE: &str =
    "must have 1 to 32 characters from a-z, 0-9, '_' and '-', starting with a letter or digit";

/// Slug naming an agent runtime (`^[a-z0-9][a-z0-9_-]{0,31}$`). Validated
/// because it is typed by users and later used to select an adapter.
#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(try_from = "String")]
pub struct RuntimeId(String);

impl RuntimeId {
    pub fn parse(raw: &str, correlation_id: &CorrelationId) -> Result<Self, CortexError> {
        Self::try_from(raw.to_owned()).map_err(|problem| {
            CortexError::new(
                "validation.invalid_runtime_id",
                ErrorCategory::User,
                format!("Runtime id {problem}"),
                correlation_id,
            )
            .with_remediation("Use the id of a registered runtime.")
        })
    }

    pub fn as_str(&self) -> &str {
        &self.0
    }
}

impl TryFrom<String> for RuntimeId {
    type Error = String;

    fn try_from(raw: String) -> Result<Self, String> {
        let is_slug_char = |byte: u8| byte.is_ascii_lowercase() || byte.is_ascii_digit();
        let bytes = raw.as_bytes();
        let valid = (1..=32).contains(&bytes.len())
            && is_slug_char(bytes[0])
            && bytes
                .iter()
                .all(|&byte| is_slug_char(byte) || byte == b'_' || byte == b'-');
        if valid {
            Ok(Self(raw))
        } else {
            Err(RUNTIME_ID_RULE.to_owned())
        }
    }
}

impl fmt::Display for RuntimeId {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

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
    fn opaque_ids_round_trip_as_plain_strings() {
        let id = AgentId::generate(&FixedId);

        assert_eq!(id.as_str(), "corr-1");
        assert_eq!(id.to_string(), "corr-1");
        assert_eq!(serde_json::to_string(&id).unwrap(), r#""corr-1""#);
        assert_eq!(
            serde_json::from_str::<AgentId>(r#""x y""#)
                .unwrap()
                .as_str(),
            "x y"
        );
        assert_eq!(
            ProjectId::from_string("p-1"),
            ProjectId::from_string(String::from("p-1"))
        );
    }

    #[test]
    fn runtime_id_accepts_slugs() {
        for raw in [
            "a",
            "0",
            "claude-code",
            "codex_cli",
            "a".repeat(32).as_str(),
        ] {
            let id = RuntimeId::parse(raw, &correlation_id()).expect(raw);
            assert_eq!(id.as_str(), raw);
        }
    }

    #[test]
    fn runtime_id_rejects_everything_else_with_a_user_error() {
        let too_long = "a".repeat(33);
        for raw in [
            "",
            "-a",
            "_a",
            "A",
            "a b",
            "a/b",
            "a.b",
            "é",
            "a\n",
            too_long.as_str(),
        ] {
            let error = RuntimeId::parse(raw, &correlation_id()).expect_err(raw);
            assert_eq!(error.code(), "validation.invalid_runtime_id", "{raw:?}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.message().contains("1 to 32 characters"), "{raw:?}");
            assert!(error.remediation().is_some());
            assert_eq!(error.correlation_id().as_str(), "corr-1");
        }
    }

    #[test]
    fn runtime_id_is_validated_when_deserialized() {
        let id: RuntimeId = serde_json::from_str(r#""claude-code""#).unwrap();
        assert_eq!(serde_json::to_string(&id).unwrap(), r#""claude-code""#);

        let error = serde_json::from_str::<RuntimeId>(r#""Not A Slug""#).unwrap_err();
        assert!(error.to_string().contains("1 to 32 characters"), "{error}");
    }
}
