use super::*;
use crate::ids::{CorrelationId, ExecutionId, ObjectiveId, SessionId, TaskId};
use crate::model_routing::{ModelDecision, ModelSource};
use crate::task::{AttemptEnd, AttemptOutcome, AttemptStart, Cause, FailureClass};
use crate::testing::SequentialIds;

fn runtime(raw: &str) -> RuntimeId {
    RuntimeId::parse(raw, &CorrelationId::generate(&SequentialIds::new("c"))).expect(raw)
}

fn at(millis: i64) -> Timestamp {
    Timestamp::from_unix_millis(millis)
}

/// An attempt on `runtime_id` with `model`, ended by `kind` when given.
fn attempt(
    number: u32,
    runtime_id: &str,
    model: Option<&str>,
    kind: Option<RuntimeErrorKind>,
) -> Execution {
    let mut execution = Execution::start(
        TaskId::from_string("task"),
        ObjectiveId::from_string("objective"),
        number,
        None,
        AttemptStart {
            execution_id: ExecutionId::from_string(format!("exec-{number}")),
            agent_id: AgentId::from_string(format!("agent-{runtime_id}")),
            runtime_id: runtime(runtime_id),
            session_id: SessionId::from_string("session"),
            process_refs: Vec::new(),
            routing: None,
        },
        at(1),
    );
    if let Some(model) = model {
        assert!(execution.set_model(ModelDecision {
            model: model.to_owned(),
            source: ModelSource::Default,
            fallback: None,
            router_answer: None,
            router_latency_ms: None,
            reused_from: None,
            resolved: None,
            decided_at: at(1),
        }));
    }
    if let Some(kind) = kind {
        execution
            .finish(
                &AttemptEnd {
                    outcome: AttemptOutcome::Failed,
                    cause: Some(Cause::new(kind.cause_code(), "limit")),
                    failure_class: Some(FailureClass::Retryable),
                    result: None,
                },
                at(2),
            )
            .expect("a running attempt fails");
    }
    execution
}

fn offer<'a>(runtime_id: &'a RuntimeId, workers: usize, models: &[&'a str]) -> Offer<'a> {
    Offer {
        runtime_id,
        workers,
        models: models.to_vec(),
    }
}

#[test]
fn messages_of_each_kind_are_classified_with_their_status_and_provider_code() {
    let cases = [
        (
            "runtime_error",
            "API Error: 429 {\"type\":\"error\",\"error\":{\"type\":\"rate_limit_error\"}}",
            RuntimeErrorKind::RateLimited,
            Some(429),
            Some("rate_limit_error"),
        ),
        (
            "runtime_error",
            "You've hit your 5-hour limit · resets 9pm (America/Sao_Paulo)",
            RuntimeErrorKind::UsageLimit,
            None,
            None,
        ),
        (
            "runtime_error",
            "Fable 5.2 requires usage credits. Switch to another model, or manage usage credits at \
             https://claude.ai/settings/usage?from=cc_cli_limit_message, to continue.",
            RuntimeErrorKind::ModelUnavailable,
            None,
            None,
        ),
        (
            "runtime_error",
            "API Error: 404 {\"error\":{\"type\":\"not_found_error\",\"message\":\"model: x\"}} model not found",
            RuntimeErrorKind::ModelUnavailable,
            Some(404),
            None,
        ),
        (
            "runtime_error",
            "Claude AI usage limit reached|1764612000",
            RuntimeErrorKind::UsageLimit,
            None,
            None,
        ),
        (
            "runtime_error",
            "status 429: You exceeded your current quota (insufficient_quota)",
            RuntimeErrorKind::UsageLimit,
            Some(429),
            Some("insufficient_quota"),
        ),
        (
            "runtime_error",
            "API Error: 400 prompt is too long: 210000 tokens > 200000 maximum",
            RuntimeErrorKind::ContextWindow,
            Some(400),
            None,
        ),
        (
            "runtime_error",
            "Invalid API key · Please run /login",
            RuntimeErrorKind::Authentication,
            None,
            None,
        ),
        (
            "runtime_error",
            "API Error: 401 {\"error\":{\"type\":\"authentication_error\"}}",
            RuntimeErrorKind::Authentication,
            Some(401),
            Some("authentication_error"),
        ),
        (
            "runtime_error",
            "API Error: 529 {\"error\":{\"type\":\"overloaded_error\"}}",
            RuntimeErrorKind::ProviderUnavailable,
            Some(529),
            Some("overloaded_error"),
        ),
        (
            "runtime_error",
            "Request timed out after 600s",
            RuntimeErrorKind::Timeout,
            None,
            None,
        ),
        (
            "runtime_error",
            "fetch failed: connect ECONNREFUSED 127.0.0.1:443",
            RuntimeErrorKind::Connection,
            None,
            None,
        ),
        (
            "process_exited",
            "exit code 3",
            RuntimeErrorKind::AgentInternal,
            None,
            None,
        ),
        (
            "runtime_error",
            "something went wrong",
            RuntimeErrorKind::Unknown,
            None,
            None,
        ),
        (
            "interrupted",
            "API Error: 429 rate limit",
            RuntimeErrorKind::Interrupted,
            Some(429),
            None,
        ),
    ];
    for (cause, message, kind, status, code) in cases {
        let classified = classify(cause, message);
        assert_eq!(classified.kind, kind, "{message}");
        assert_eq!(classified.http_status, status, "{message}");
        assert_eq!(classified.provider_code.as_deref(), code, "{message}");
    }
}

#[test]
fn a_number_that_is_not_an_http_status_is_not_read_as_one() {
    assert_eq!(http_status("used 4290 tokens"), None);
    assert_eq!(http_status("port 443 failed"), None);
    assert_eq!(http_status("error 4291"), None);
    assert_eq!(http_status("http/1.1 503 service unavailable"), Some(503));
}

#[test]
fn cause_codes_round_trip_and_keep_the_old_codes_for_unclassified_failures() {
    for kind in RuntimeErrorKind::ALL {
        assert_eq!(
            RuntimeErrorKind::of_cause_code(&kind.cause_code()),
            Some(kind)
        );
        assert_eq!(RuntimeErrorKind::parse(kind.as_str()), Some(kind));
    }
    assert_eq!(
        RuntimeErrorKind::Unknown.cause_code(),
        "runtime.turn_runtime_error"
    );
    assert!(is_fallback_code("runtime.rate_limited"));
    assert!(is_fallback_code("runtime.authentication"));
    assert!(!is_fallback_code("runtime.timeout"));
    assert!(!is_fallback_code("runtime.turn_runtime_error"));
}

#[test]
fn a_limit_switches_to_the_next_model_of_the_same_runtime_never_one_that_failed() {
    let claude = runtime("claude-code");
    let first = attempt(
        1,
        "claude-code",
        Some("opus"),
        Some(RuntimeErrorKind::RateLimited),
    );
    let second = attempt(2, "claude-code", Some("sonnet"), None);
    let offers = [offer(&claude, 1, &["opus", "sonnet", "haiku"])];
    assert_eq!(
        plan(
            RuntimeErrorKind::ModelUnavailable,
            &second,
            &[&first, &second],
            &offers
        ),
        Plan::SwitchModel {
            model: "haiku".to_owned(),
            avoid_runtimes: Vec::new(),
        }
    );
}

#[test]
fn with_no_model_left_the_task_goes_to_another_runtime_and_avoids_this_one() {
    let claude = runtime("claude-code");
    let codex = runtime("codex");
    let first = attempt(
        1,
        "claude-code",
        Some("opus"),
        Some(RuntimeErrorKind::RateLimited),
    );
    let second = attempt(2, "claude-code", Some("sonnet"), None);
    let offers = [
        offer(&claude, 1, &["opus", "sonnet"]),
        offer(&codex, 1, &[]),
    ];
    assert_eq!(
        plan(
            RuntimeErrorKind::RateLimited,
            &second,
            &[&first, &second],
            &offers
        ),
        Plan::OtherRuntime {
            avoid_runtimes: vec![claude.clone()],
            waiting: false,
        }
    );
}

/// The 2026-12-01 run: the account's 5-hour limit holds for every model, so
/// no other model of the runtime is tried; with no agent of another runtime
/// the task waits for one instead of failing.
#[test]
fn an_account_limit_goes_to_another_runtime_never_to_another_model() {
    let claude = runtime("claude-code");
    let codex = runtime("codex");
    let failed = attempt(1, "claude-code", Some("sonnet"), None);
    let models = ["sonnet", "opus", "haiku", "fable"];
    assert_eq!(
        plan(
            RuntimeErrorKind::UsageLimit,
            &failed,
            &[&failed],
            &[offer(&claude, 1, &models), offer(&codex, 1, &[])]
        ),
        Plan::OtherRuntime {
            avoid_runtimes: vec![claude.clone()],
            waiting: false,
        }
    );
    assert_eq!(
        plan(
            RuntimeErrorKind::UsageLimit,
            &failed,
            &[&failed],
            &[offer(&claude, 1, &models)]
        ),
        Plan::OtherRuntime {
            avoid_runtimes: vec![claude.clone()],
            waiting: true,
        }
    );
}

#[test]
fn a_refused_credential_never_retries_the_same_runtime() {
    let claude = runtime("claude-code");
    let codex = runtime("codex");
    let failed = attempt(1, "claude-code", Some("opus"), None);
    let offers = [
        offer(&claude, 2, &["opus", "sonnet"]),
        offer(&codex, 1, &[]),
    ];
    assert_eq!(
        plan(
            RuntimeErrorKind::Authentication,
            &failed,
            &[&failed],
            &offers
        ),
        Plan::OtherRuntime {
            avoid_runtimes: vec![claude.clone()],
            waiting: false,
        }
    );
    let alone = [offer(&claude, 2, &["opus", "sonnet"])];
    assert_eq!(
        plan(
            RuntimeErrorKind::Authentication,
            &failed,
            &[&failed],
            &alone
        ),
        Plan::OtherRuntime {
            avoid_runtimes: vec![claude.clone()],
            waiting: true,
        }
    );
}

#[test]
fn a_runtime_without_model_switching_is_exhausted_by_one_limit() {
    let codex = runtime("codex");
    let failed = attempt(1, "codex", None, None);
    let offers = [offer(&codex, 1, &[])];
    assert_eq!(
        plan(RuntimeErrorKind::RateLimited, &failed, &[&failed], &offers),
        Plan::OtherRuntime {
            avoid_runtimes: vec![codex.clone()],
            waiting: true,
        }
    );
}

#[test]
fn the_loop_guard_stops_after_the_most_fallbacks_a_task_may_run() {
    let claude = runtime("claude-code");
    let models = ["m1", "m2", "m3", "m4", "m5", "m6"];
    let earlier: Vec<Execution> = (1..=3)
        .map(|n| {
            attempt(
                n,
                "claude-code",
                Some(models[n as usize - 1]),
                Some(RuntimeErrorKind::ProviderUnavailable),
            )
        })
        .collect();
    let failed = attempt(4, "claude-code", Some("m4"), None);
    let mut all: Vec<&Execution> = earlier.iter().collect();
    all.push(&failed);
    let offers = [offer(&claude, 1, &models)];
    assert!(matches!(
        plan(
            RuntimeErrorKind::ProviderUnavailable,
            &failed,
            &all,
            &offers
        ),
        Plan::NoAlternative {
            code: "task.fallbacks_exhausted",
            ..
        }
    ));
}

#[test]
fn the_next_attempt_is_told_what_the_previous_one_stopped_on() {
    let failed = attempt(
        1,
        "claude-code",
        Some("opus"),
        Some(RuntimeErrorKind::RateLimited),
    );
    let note = continuation_note(&failed).expect("a fallback cause gets a note");
    assert!(note.contains("runtime.rate_limited"));
    assert!(note.contains("model opus"));
    let timeout = attempt(1, "claude-code", None, Some(RuntimeErrorKind::Timeout));
    assert!(continuation_note(&timeout).is_none());
}
