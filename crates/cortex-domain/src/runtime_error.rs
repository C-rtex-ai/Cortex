//! Runtime errors and model fallback (WIT-58, ADR 0057). A failed turn's
//! message is classified from the runtime's own text, so the Core tells a
//! limit (429, usage, context window, an overloaded provider) from a bad
//! credential or a dropped connection, and decides where the Task goes next:
//! another model of the same runtime first, then an Agent of another runtime.
//! Nothing is guessed beyond the markers listed here: an unrecognized failure
//! stays `unknown` and is retried as before.
//!
//! The fallback state is derived from the Task's Executions (each records its
//! runtime, model and cause), so a restart recovers it and a model that failed
//! never comes back in the same Task. At most [`MAX_FALLBACKS`] fallbacks run
//! per Task; past that, or with no alternative, the Task fails with a cause
//! that tells the person why.

use std::collections::BTreeSet;

use serde::{Deserialize, Serialize};

use crate::execution::Execution;
use crate::ids::{AgentId, RuntimeId};
use crate::time::Timestamp;

/// The most fallbacks one Task may run: the loop guard.
pub const MAX_FALLBACKS: usize = 3;

/// What kind of failure a turn reported.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum RuntimeErrorKind {
    /// Too many requests (HTTP 429).
    RateLimited,
    /// A usage, quota or billing limit of the account: every model of the
    /// runtime shares it, so only another runtime helps.
    UsageLimit,
    /// This model is not available to the account (it needs credits it does
    /// not have, the plan does not include it, it does not exist): another
    /// model of the same runtime may work.
    ModelUnavailable,
    /// The model's context window was exceeded.
    ContextWindow,
    /// The credential was refused or is missing (401/403, not logged in).
    Authentication,
    /// The provider failed or is overloaded (5xx, 529).
    ProviderUnavailable,
    Timeout,
    Connection,
    /// The agent's process ended without a result.
    AgentInternal,
    Interrupted,
    Unknown,
}

/// Where a failure sends the Task next.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Recovery {
    /// The same Agent and model, after the retry policy's delay.
    Retry,
    /// Another model of the same runtime, else another runtime.
    OtherModel,
    /// Another runtime: this one's credential failed, repeating cannot help.
    OtherRuntime,
    /// Nothing: an interrupt is a decision.
    None,
}

impl RuntimeErrorKind {
    pub const ALL: [Self; 11] = [
        Self::RateLimited,
        Self::UsageLimit,
        Self::ModelUnavailable,
        Self::ContextWindow,
        Self::Authentication,
        Self::ProviderUnavailable,
        Self::Timeout,
        Self::Connection,
        Self::AgentInternal,
        Self::Interrupted,
        Self::Unknown,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::RateLimited => "rate_limited",
            Self::UsageLimit => "usage_limit",
            Self::ModelUnavailable => "model_unavailable",
            Self::ContextWindow => "context_window",
            Self::Authentication => "authentication",
            Self::ProviderUnavailable => "provider_unavailable",
            Self::Timeout => "timeout",
            Self::Connection => "connection",
            Self::AgentInternal => "agent_internal",
            Self::Interrupted => "interrupted",
            Self::Unknown => "unknown",
        }
    }

    pub fn parse(text: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.as_str() == text)
    }

    pub fn recovery(self) -> Recovery {
        match self {
            Self::RateLimited
            | Self::ModelUnavailable
            | Self::ContextWindow
            | Self::ProviderUnavailable => Recovery::OtherModel,
            // The account's limit and its credential hold for every model.
            Self::UsageLimit | Self::Authentication => Recovery::OtherRuntime,
            Self::Timeout | Self::Connection | Self::AgentInternal | Self::Unknown => {
                Recovery::Retry
            }
            Self::Interrupted => Recovery::None,
        }
    }

    /// Whether trying again (somewhere) can help. A refused credential is
    /// never repeated on the same runtime, but another runtime may take it.
    pub fn retryable(self) -> bool {
        self != Self::Interrupted
    }

    /// The cause code of an attempt that failed this way. Unclassified
    /// failures keep the codes they had before (`runtime.turn_<cause>`).
    pub fn cause_code(self) -> String {
        match self {
            Self::Interrupted => "runtime.turn_interrupted".to_owned(),
            Self::AgentInternal => "runtime.turn_process_exited".to_owned(),
            Self::Unknown => "runtime.turn_runtime_error".to_owned(),
            kind => format!("runtime.{}", kind.as_str()),
        }
    }

    /// The kind a cause code names, for the codes [`Self::cause_code`] gives.
    pub fn of_cause_code(code: &str) -> Option<Self> {
        Self::ALL.into_iter().find(|kind| kind.cause_code() == code)
    }

    /// Whether the failure is tied to the model (another model may work).
    fn model_scoped(self) -> bool {
        self.recovery() == Recovery::OtherModel
    }
}

/// Whether `code` is the cause of an attempt that ran a fallback: those are
/// bounded by [`MAX_FALLBACKS`], not by the Task's retry policy.
pub fn is_fallback_code(code: &str) -> bool {
    RuntimeErrorKind::of_cause_code(code).is_some_and(|kind| {
        matches!(
            kind.recovery(),
            Recovery::OtherModel | Recovery::OtherRuntime
        )
    })
}

/// A classified failure: its kind and what the text says of HTTP and the
/// provider, when it says it.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ClassifiedError {
    pub kind: RuntimeErrorKind,
    pub http_status: Option<u16>,
    pub provider_code: Option<String>,
}

/// Error codes providers put in their messages, as written.
const PROVIDER_CODES: [&str; 16] = [
    "rate_limit_error",
    "rate_limit_exceeded",
    "overloaded_error",
    "authentication_error",
    "permission_error",
    "invalid_api_key",
    "insufficient_quota",
    "billing_error",
    "usage_limit_reached",
    "context_length_exceeded",
    "request_too_large",
    "invalid_request_error",
    "server_error",
    "api_error",
    "timeout_error",
    "unauthorized",
];

const AUTHENTICATION: [&str; 14] = [
    "authentication_error",
    "authentication failed",
    "invalid api key",
    "invalid_api_key",
    "invalid x-api-key",
    "api key not valid",
    "not logged in",
    "please run /login",
    "auth login",
    "unauthorized",
    "oauth token has expired",
    "permission_error",
    "invalid credentials",
    "missing credentials",
];
const CONTEXT_WINDOW: [&str; 9] = [
    "prompt is too long",
    "context window",
    "context_length_exceeded",
    "maximum context length",
    "context length",
    "input is too long",
    "request_too_large",
    "too many input tokens",
    "exceeds the context",
];
const MODEL_UNAVAILABLE: [&str; 12] = [
    "requires usage credits",
    "switch to another model",
    "model_not_found",
    "model not found",
    "unknown model",
    "invalid model",
    "model is not available",
    "not available on your plan",
    "not available for your account",
    "does not have access to model",
    "do not have access to the model",
    "model is not supported",
];
const USAGE_LIMIT: [&str; 13] = [
    "usage limit",
    "usage_limit_reached",
    "insufficient_quota",
    "exceeded your current quota",
    "quota exceeded",
    "credit balance",
    "billing_error",
    "out of credits",
    "hit your limit",
    "weekly limit",
    "5-hour limit",
    "session limit",
    "spending limit",
];
const RATE_LIMITED: [&str; 5] = [
    "rate limit",
    "rate_limit",
    "ratelimit",
    "too many requests",
    "throttl",
];
const PROVIDER_UNAVAILABLE: [&str; 9] = [
    "overloaded",
    "service unavailable",
    "internal server error",
    "bad gateway",
    "server_error",
    "api_error",
    "temporarily unavailable",
    "upstream",
    "provider unavailable",
];
const TIMEOUT: [&str; 5] = [
    "timed out",
    "timeout",
    "etimedout",
    "deadline exceeded",
    "took too long",
];
const CONNECTION: [&str; 13] = [
    "econnrefused",
    "econnreset",
    "enotfound",
    "eai_again",
    "network error",
    "connection refused",
    "connection reset",
    "connection error",
    "fetch failed",
    "socket hang up",
    "unable to connect",
    "could not resolve host",
    "failed to connect",
];

/// Classifies a failed turn from its `cause` (`TurnFailureKind::as_str`) and
/// the runtime's message.
pub fn classify(cause: &str, message: &str) -> ClassifiedError {
    let text = message.to_lowercase();
    let http_status = http_status(&text);
    let provider_code = PROVIDER_CODES
        .iter()
        .find(|code| text.contains(*code))
        .map(|code| (*code).to_owned());
    let has = |markers: &[&str]| markers.iter().any(|marker| text.contains(marker));
    let status_in = |codes: &[u16]| http_status.is_some_and(|status| codes.contains(&status));
    let kind = if cause == "interrupted" {
        RuntimeErrorKind::Interrupted
    } else if status_in(&[401, 403]) || has(&AUTHENTICATION) {
        RuntimeErrorKind::Authentication
    } else if status_in(&[413]) || has(&CONTEXT_WINDOW) {
        RuntimeErrorKind::ContextWindow
    } else if has(&MODEL_UNAVAILABLE) {
        RuntimeErrorKind::ModelUnavailable
    } else if has(&USAGE_LIMIT) {
        RuntimeErrorKind::UsageLimit
    } else if status_in(&[429]) || has(&RATE_LIMITED) {
        RuntimeErrorKind::RateLimited
    } else if status_in(&[500, 502, 503, 504, 529]) || has(&PROVIDER_UNAVAILABLE) {
        RuntimeErrorKind::ProviderUnavailable
    } else if status_in(&[408]) || has(&TIMEOUT) {
        RuntimeErrorKind::Timeout
    } else if has(&CONNECTION) {
        RuntimeErrorKind::Connection
    } else if cause == "process_exited" {
        RuntimeErrorKind::AgentInternal
    } else {
        RuntimeErrorKind::Unknown
    };
    ClassifiedError {
        kind,
        http_status,
        provider_code,
    }
}

/// The first HTTP error status (400-599) the text names after `error`,
/// `status`, `http` or `code`, as in `API Error: 429` or `status 503`.
fn http_status(text: &str) -> Option<u16> {
    let bytes = text.as_bytes();
    (0..bytes.len().saturating_sub(2)).find_map(|start| {
        let digits = bytes.get(start..start + 3)?;
        let bounded = !bytes.get(start + 3).is_some_and(u8::is_ascii_digit)
            && !(start > 0 && bytes[start - 1].is_ascii_digit());
        if !bounded || !digits.iter().all(u8::is_ascii_digit) {
            return None;
        }
        let status: u16 = std::str::from_utf8(digits).ok()?.parse().ok()?;
        let before = &text[start.saturating_sub(16)..start];
        ((400..600).contains(&status)
            && ["error", "status", "http", "code"]
                .iter()
                .any(|word| before.contains(word)))
        .then_some(status)
    })
}

/// Where the next attempt of a Task goes after a fallback, recorded on the
/// Task: the Router and the model of the turn follow it.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct Fallback {
    /// The kind of the failure that caused it.
    pub error: RuntimeErrorKind,
    /// The Agent the next attempt stays on, to switch model in its Session.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub agent_id: Option<AgentId>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub runtime_id: Option<RuntimeId>,
    /// The model the next attempt runs on `runtime_id`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub model: Option<String>,
    /// Runtimes no attempt of the Task runs on again: a refused credential,
    /// or every model it offers failed.
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pub avoid_runtimes: Vec<RuntimeId>,
    pub decided_at: Timestamp,
}

/// A runtime the project can run the Task on: its Workers and the models it
/// switches between (empty when it keeps its own model).
#[derive(Debug, Clone)]
pub struct Offer<'a> {
    pub runtime_id: &'a RuntimeId,
    pub workers: usize,
    pub models: Vec<&'a str>,
}

/// What a fallback decides.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Plan {
    /// Same Agent, another model of its runtime.
    SwitchModel {
        model: String,
        avoid_runtimes: Vec<RuntimeId>,
    },
    /// An Agent of another runtime. `waiting`: the project has no such
    /// Agent now, so the Task waits `READY` until one exists (an orchestrator
    /// or the person adds it) instead of failing.
    OtherRuntime {
        avoid_runtimes: Vec<RuntimeId>,
        waiting: bool,
    },
    /// The loop guard: the Task fails with this cause.
    NoAlternative { code: &'static str, message: String },
}

/// The fallback after `failed` (the attempt that just failed with `kind`,
/// not yet ended) given the Task's `earlier` Executions and the runtimes the
/// project offers. Only for kinds whose recovery is a fallback.
pub fn plan(
    kind: RuntimeErrorKind,
    failed: &Execution,
    earlier: &[&Execution],
    offers: &[Offer<'_>],
) -> Plan {
    let fallback_failures: Vec<(&RuntimeId, Option<&str>, RuntimeErrorKind)> = earlier
        .iter()
        .filter(|execution| execution.execution_id() != failed.execution_id())
        .filter_map(|execution| {
            let kind = RuntimeErrorKind::of_cause_code(&execution.cause()?.code)?;
            matches!(
                kind.recovery(),
                Recovery::OtherModel | Recovery::OtherRuntime
            )
            .then(|| {
                (
                    execution.runtime_id(),
                    execution.model().map(|decision| decision.model.as_str()),
                    kind,
                )
            })
        })
        .chain([(
            failed.runtime_id(),
            failed.model().map(|decision| decision.model.as_str()),
            kind,
        )])
        .collect();
    if fallback_failures.len() > MAX_FALLBACKS {
        return Plan::NoAlternative {
            code: "task.fallbacks_exhausted",
            message: format!(
                "{} attempts failed on limits or credentials ({} on {}); the {MAX_FALLBACKS} \
                 fallbacks a task may run are used",
                fallback_failures.len(),
                kind.as_str(),
                failed.runtime_id()
            ),
        };
    }
    let failed_models = |runtime: &RuntimeId| -> BTreeSet<&str> {
        fallback_failures
            .iter()
            .filter(|(on, model, kind)| *on == runtime && kind.model_scoped() && model.is_some())
            .filter_map(|(_, model, _)| *model)
            .collect()
    };
    let offered = |runtime: &RuntimeId| offers.iter().find(|offer| offer.runtime_id == runtime);
    let exhausted = |runtime: &RuntimeId| {
        let failures: Vec<_> = fallback_failures
            .iter()
            .filter(|(on, _, _)| *on == runtime)
            .collect();
        if failures.iter().any(|(_, _, kind)| !kind.model_scoped()) {
            return true;
        }
        match offered(runtime) {
            Some(offer) if !offer.models.is_empty() => {
                let failed = failed_models(runtime);
                offer.models.iter().all(|model| failed.contains(model))
            }
            _ => !failures.is_empty(),
        }
    };
    let avoid_runtimes: Vec<RuntimeId> = offers
        .iter()
        .map(|offer| offer.runtime_id)
        .chain(fallback_failures.iter().map(|(on, _, _)| *on))
        .collect::<BTreeSet<_>>()
        .into_iter()
        .filter(|runtime| exhausted(runtime))
        .cloned()
        .collect();
    if kind.recovery() == Recovery::OtherModel {
        let tried = failed_models(failed.runtime_id());
        if let Some(model) = offered(failed.runtime_id()).and_then(|offer| {
            offer
                .models
                .iter()
                .find(|model| !tried.contains(*model))
                .copied()
        }) {
            return Plan::SwitchModel {
                model: model.to_owned(),
                avoid_runtimes,
            };
        }
    }
    let waiting = !offers
        .iter()
        .any(|offer| offer.workers > 0 && !avoid_runtimes.contains(offer.runtime_id));
    Plan::OtherRuntime {
        avoid_runtimes,
        waiting,
    }
}

/// Why a Task waits for an Agent of another runtime, for people and the
/// coordinator: what failed and what unblocks it.
pub fn waiting_note(kind: RuntimeErrorKind, failed: &Execution) -> String {
    let model = failed.model().map_or_else(String::new, |decision| {
        format!(", model {}", decision.model)
    });
    format!(
        "{} on runtime {}{model}, and no agent of another runtime can take the task: it waits \
         until one exists (create a worker on a runtime list_runtimes shows available), or a \
         person moves it back once the cause is fixed",
        kind.as_str(),
        failed.runtime_id()
    )
}

/// What the next attempt is told about the one before it, when that one
/// stopped on a limit or a credential: the work it did stays in the folder.
pub fn continuation_note(previous: &Execution) -> Option<String> {
    let cause = previous.cause()?;
    if !is_fallback_code(&cause.code) {
        return None;
    }
    let model = previous.model().map_or_else(String::new, |decision| {
        format!(", model {}", decision.model)
    });
    Some(format!(
        "The previous attempt ({}, agent {}, runtime {}{model}) stopped: {} ({}). What it \
         changed in the project folder is still there: check it and continue the task from \
         there instead of starting over.\n",
        previous.attempt_number(),
        previous.agent_id(),
        previous.runtime_id(),
        cause.code,
        cause.message
    ))
}

#[cfg(test)]
mod tests;
