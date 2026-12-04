//! The one place a `CortexError` becomes what an MCP client sees (ADR 0008):
//! a stable `kind` a client can branch on, the structured error object of a
//! tool result and of an authentication refusal. The cause chain never leaves
//! the Core: paths and OS details stay in its log, found by `correlation_id`.

use cortex_application::{CortexError, ErrorCategory};
use serde_json::{Map, Value};

/// `kind` of every error the schema of a tool produces.
pub(crate) const INVALID_ARGUMENT: &str = "invalid_argument";
pub(crate) const AUTHORIZATION_ERROR: &str = "authorization_error";

/// The `kind` of `error`: the table of codes first, then its category.
pub(crate) fn kind(error: &CortexError) -> &'static str {
    kind_of(error.code(), error.category())
}

fn kind_of(code: &str, category: ErrorCategory) -> &'static str {
    match code {
        "agent.not_found"
        | "project.not_found"
        | "task.not_found"
        | "objective.not_found"
        | "execution.not_found"
        | "message.not_found"
        | "proposal.not_found"
        | "agent.runtime_not_registered" => "not_found",
        "agent.state_conflict"
        | "task.state_conflict"
        | "objective.state_conflict"
        | "core.not_ready"
        | "resource.limit_reached"
        | "runtime.turn_in_progress"
        | "message.inbox_full"
        | "message.sender_limit"
        | "message.expired"
        | "message.recipient_unavailable"
        | "message.no_coordinator"
        | "message.coordinator_ambiguous"
        | "proposal.superseded"
        | "proposal.already_decided"
        | "proposal.too_many_pending" => "state_conflict",
        "runtime.unsupported_in_terminal_mode"
        | "runtime.capability_missing"
        | "agent.orchestrator_needs_structured"
        | "agent.pause_unsupported" => "unsupported",
        "permission.denied" | "message.out_of_scope" => AUTHORIZATION_ERROR,
        _ if code.starts_with("auth.") => AUTHORIZATION_ERROR,
        _ => match category {
            ErrorCategory::User => INVALID_ARGUMENT,
            ErrorCategory::Integration => "runtime_error",
            ErrorCategory::Internal => "internal_error",
        },
    }
}

/// `{ kind, code, message, remediation?, correlation_id, agent_id? }`.
pub(crate) fn error_object(error: &CortexError, agent_id: Option<&str>) -> Value {
    let mut object = Map::new();
    object.insert("kind".to_owned(), kind(error).into());
    object.insert("code".to_owned(), error.code().into());
    object.insert("message".to_owned(), error.message().into());
    if let Some(remediation) = error.remediation() {
        object.insert("remediation".to_owned(), remediation.into());
    }
    object.insert(
        "correlation_id".to_owned(),
        error.correlation_id().as_str().into(),
    );
    if let Some(agent_id) = agent_id {
        object.insert("agent_id".to_owned(), agent_id.into());
    }
    Value::Object(object)
}

#[cfg(test)]
mod tests {
    use super::*;

    // The Application layer does not export `CorrelationId`, so a surface
    // cannot build a `CortexError`: the table is checked on the code and the
    // category, which are all `kind` reads. The whole error object is covered
    // by the integration tests of the composition root.
    #[test]
    fn the_code_table_decides_before_the_category() {
        let cases = [
            ("agent.not_found", ErrorCategory::User, "not_found"),
            ("project.not_found", ErrorCategory::User, "not_found"),
            ("task.not_found", ErrorCategory::User, "not_found"),
            ("objective.not_found", ErrorCategory::User, "not_found"),
            (
                "agent.runtime_not_registered",
                ErrorCategory::User,
                "not_found",
            ),
            (
                "agent.state_conflict",
                ErrorCategory::User,
                "state_conflict",
            ),
            ("task.state_conflict", ErrorCategory::User, "state_conflict"),
            (
                "objective.state_conflict",
                ErrorCategory::User,
                "state_conflict",
            ),
            ("core.not_ready", ErrorCategory::User, "state_conflict"),
            (
                "resource.limit_reached",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "runtime.turn_in_progress",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "runtime.unsupported_in_terminal_mode",
                ErrorCategory::User,
                "unsupported",
            ),
            (
                "runtime.capability_missing",
                ErrorCategory::User,
                "unsupported",
            ),
            (
                "permission.denied",
                ErrorCategory::User,
                "authorization_error",
            ),
            (
                "auth.credential_missing",
                ErrorCategory::User,
                "authorization_error",
            ),
            (
                "auth.credential_invalid",
                ErrorCategory::User,
                "authorization_error",
            ),
            ("execution.not_found", ErrorCategory::User, "not_found"),
            ("message.not_found", ErrorCategory::User, "not_found"),
            ("message.inbox_full", ErrorCategory::User, "state_conflict"),
            (
                "message.sender_limit",
                ErrorCategory::User,
                "state_conflict",
            ),
            ("message.expired", ErrorCategory::User, "state_conflict"),
            (
                "message.recipient_unavailable",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "message.no_coordinator",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "message.coordinator_ambiguous",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "message.out_of_scope",
                ErrorCategory::User,
                "authorization_error",
            ),
            ("proposal.not_found", ErrorCategory::User, "not_found"),
            ("proposal.superseded", ErrorCategory::User, "state_conflict"),
            (
                "proposal.already_decided",
                ErrorCategory::User,
                "state_conflict",
            ),
            (
                "proposal.too_many_pending",
                ErrorCategory::User,
                "state_conflict",
            ),
            // A listed code wins whatever its category says.
            ("agent.not_found", ErrorCategory::Internal, "not_found"),
            (
                "permission.denied",
                ErrorCategory::Integration,
                "authorization_error",
            ),
        ];
        for (code, category, expected) in cases {
            assert_eq!(kind_of(code, category), expected, "{code}");
        }
    }

    #[test]
    fn any_other_code_follows_its_category() {
        assert_eq!(
            kind_of("agent.invalid_name", ErrorCategory::User),
            "invalid_argument"
        );
        assert_eq!(
            kind_of("runtime.start_failed", ErrorCategory::Integration),
            "runtime_error"
        );
        assert_eq!(
            kind_of("storage.write_failed", ErrorCategory::Internal),
            "internal_error"
        );
    }

    #[test]
    fn only_codes_of_the_auth_family_count_as_authentication() {
        assert_eq!(
            kind_of("authored.thing", ErrorCategory::User),
            "invalid_argument"
        );
    }
}
