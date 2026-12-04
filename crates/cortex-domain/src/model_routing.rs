//! Model routing (S13.1, ADR 0030): which model the turn of a Task's attempt
//! runs on, on a runtime that can switch models between turns
//! ([`MODEL_SWITCHING`]). In order:
//!
//! 0. after a limit, the model the Task's fallback chose (WIT-58, ADR 0057):
//!    the failed model never runs again in the Task, even one it names;
//! 1. the model the Task names (`Task::model`), always;
//! 2. with Automatic Decisions off, the Default Model of the settings;
//! 3. with it on, what an earlier attempt of the same Task decided
//!    automatically (one router call per Task, reused by its retries);
//! 4. else the local router's answer, validated against the models the runtime
//!    declares, or the Default Model with the stable reason it was not used.
//!
//! The router only picks a model: nothing it answers authorizes anything, and
//! it is given the Task's title and description, redacted, never a file.

use serde::{Deserialize, Serialize};
use serde_json::{Value, json};

use crate::ids::ExecutionId;
use crate::redaction::Redactor;
use crate::task::Task;
use crate::time::Timestamp;

/// The capability of a runtime whose session can change model between turns
/// (`RuntimeSession::set_model`). A Task that names a model needs it.
pub const MODEL_SWITCHING: &str = "model_switching";
/// The longest model name a Task or the settings may give.
pub const MAX_MODEL_CHARS: usize = 64;
/// The id of the one question the router is asked: the benchmark's format.
pub const ROUTER_QUESTION: &str = "department";
/// The most characters of the Task's text the router is given.
pub const MAX_ROUTER_TEXT_CHARS: usize = 4_000;

/// The router's options, as the benchmark names them, and each one's
/// description, verbatim from it (`kev_claude_model_routing_benchmark_30`).
const OPTIONS: [(&str, &str); 3] = [
    (
        "Opus",
        "Higher-cost, higher-capability choice for difficult multi-step reasoning, long-horizon coding, architecture, and tasks where reducing serious errors or rework may justify the extra cost.",
    ),
    (
        "Sonnet",
        "Balanced capability, speed, and cost; a strong default for production coding, debugging, and complex but bounded tasks.",
    ),
    (
        "Haiku",
        "Lowest-cost, fastest choice; suited to high-volume or latency-sensitive classification, extraction, summarization, and routine transformations when requirements are bounded and outputs can be validated.",
    ),
];
/// The question that closes every benchmark instruction.
const QUESTION: &str = "Which model should handle this task? Choose exactly one model, balancing expected quality, latency, and total cost, including likely retries and rework.";

/// Who chose the model of an attempt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
pub enum ModelSource {
    /// The Task names it (manual override).
    Task,
    /// The router answered it.
    Router,
    /// Automatic Decisions was off: the Default Model.
    Default,
    /// The router was asked and could not decide: the Default Model.
    Fallback,
    /// An earlier attempt hit a limit on another model (WIT-58).
    Failover,
}

impl ModelSource {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Task => "task",
            Self::Router => "router",
            Self::Default => "default",
            Self::Fallback => "fallback",
            Self::Failover => "failover",
        }
    }

    /// Decided by Automatic Decisions: what a retry of the Task reuses.
    pub fn is_automatic(self) -> bool {
        matches!(self, Self::Router | Self::Fallback)
    }
}

/// Why the router's choice was not used; the stable code is recorded.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum RouterFallback {
    /// No router is configured.
    NotConfigured,
    /// It could not be reached or failed (not running, still loading, error).
    Unavailable,
    /// It did not answer within its timeout.
    Timeout,
    /// Its answer is not one of the options.
    InvalidAnswer,
    /// It chose an option the runtime does not declare.
    UnknownModel,
}

impl RouterFallback {
    pub fn code(self) -> &'static str {
        match self {
            Self::NotConfigured => "router.not_configured",
            Self::Unavailable => "router.unavailable",
            Self::Timeout => "router.timeout",
            Self::InvalidAnswer => "router.invalid_answer",
            Self::UnknownModel => "router.unknown_model",
        }
    }
}

/// What one router call gave: its raw choice, or why there is none, and how
/// long it took.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct RouterCall {
    pub answer: Result<String, RouterFallback>,
    pub latency_ms: u64,
}

/// The model of an attempt and why (recorded on its Execution).
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ModelDecision {
    /// The name given to the runtime, e.g. `sonnet`.
    pub model: String,
    pub source: ModelSource,
    /// Why the router's choice was not used (`router.*`), for `fallback`.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub fallback: Option<String>,
    /// What the router answered, as it said it, when it answered.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_answer: Option<String>,
    /// How long the router call took, when there was one.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub router_latency_ms: Option<u64>,
    /// The earlier attempt whose automatic decision this one reuses.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub reused_from: Option<ExecutionId>,
    /// The model the runtime said it switched to (e.g. `claude-opus-5-5`).
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub resolved: Option<String>,
    pub decided_at: Timestamp,
}

/// What [`decide`] needs besides the router.
pub struct ModelInputs<'a> {
    /// The model a fallback chose after a limit, for this runtime.
    pub failover: Option<&'a str>,
    /// The Task's own model, if it names one.
    pub task_model: Option<&'a str>,
    pub automatic: bool,
    pub default_model: &'a str,
    /// The latest automatic decision of an earlier attempt of the Task, and
    /// that attempt.
    pub earlier: Option<(&'a ModelDecision, &'a ExecutionId)>,
    /// The model names the runtime declares.
    pub offered: &'a [&'a str],
    pub now: Timestamp,
}

/// The model of an attempt, by the order of the module doc. `ask` calls the
/// router; it runs at most once, and only when nothing before it decides.
pub fn decide(inputs: ModelInputs<'_>, ask: impl FnOnce() -> RouterCall) -> ModelDecision {
    let decision = |model: &str, source| ModelDecision {
        model: model.to_owned(),
        source,
        fallback: None,
        router_answer: None,
        router_latency_ms: None,
        reused_from: None,
        resolved: None,
        decided_at: inputs.now,
    };
    if let Some(model) = inputs.failover {
        return decision(model, ModelSource::Failover);
    }
    if let Some(model) = inputs.task_model {
        return decision(model, ModelSource::Task);
    }
    if !inputs.automatic {
        return decision(inputs.default_model, ModelSource::Default);
    }
    if let Some((earlier, execution_id)) = inputs.earlier {
        return ModelDecision {
            reused_from: Some(execution_id.clone()),
            resolved: None,
            decided_at: inputs.now,
            ..earlier.clone()
        };
    }
    let call = ask();
    let answer = call
        .answer
        .clone()
        .and_then(|raw| model_from_answer(&raw, inputs.offered).map(|model| (raw, model)));
    match answer {
        Ok((raw, model)) => ModelDecision {
            router_answer: Some(raw),
            router_latency_ms: Some(call.latency_ms),
            ..decision(&model, ModelSource::Router)
        },
        Err(fallback) => ModelDecision {
            fallback: Some(fallback.code().to_owned()),
            router_answer: call.answer.ok(),
            router_latency_ms: (fallback != RouterFallback::NotConfigured)
                .then_some(call.latency_ms),
            ..decision(inputs.default_model, ModelSource::Fallback)
        },
    }
}

/// The runtime's model for the router's `answer`: exactly one option (case
/// and surrounding spaces aside), which the runtime declares in lower case.
pub fn model_from_answer(answer: &str, offered: &[&str]) -> Result<String, RouterFallback> {
    let option = OPTIONS
        .iter()
        .find(|(name, _)| name.eq_ignore_ascii_case(answer.trim()))
        .ok_or(RouterFallback::InvalidAnswer)?;
    let model = option.0.to_ascii_lowercase();
    if offered.contains(&model.as_str()) {
        Ok(model)
    } else {
        Err(RouterFallback::UnknownModel)
    }
}

/// The router's request for `task`, in the benchmark's `department` format:
/// the Task's title and description, redacted and cut to
/// [`MAX_ROUTER_TEXT_CHARS`], then the benchmark's question. Nothing else of
/// the Task (no handoff, no file, no path) is sent.
pub fn router_request(task: &Task, redactor: &Redactor) -> Value {
    let text = redactor.redact(&format!("{}\n\n{}", task.title(), task.description()));
    let text: String = text.trim().chars().take(MAX_ROUTER_TEXT_CHARS).collect();
    let criteria: serde_json::Map<String, Value> = OPTIONS
        .iter()
        .map(|(name, description)| ((*name).to_owned(), json!(description)))
        .collect();
    json!({
        ROUTER_QUESTION: {
            "type": "choice",
            "instructions": format!("{text}\n\n{QUESTION}"),
            "criteria": criteria,
        }
    })
}

/// A model name a Task or the settings may give: 1 to [`MAX_MODEL_CHARS`]
/// lower-case letters, digits, `-`, `.` or `_`.
pub fn is_model_name(name: &str) -> bool {
    (1..=MAX_MODEL_CHARS).contains(&name.len())
        && name.bytes().all(|byte| {
            byte.is_ascii_lowercase() || byte.is_ascii_digit() || b"-._".contains(&byte)
        })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ids::{CorrelationId, ProjectId};
    use crate::task::{Objective, ObjectiveDraft, RetryPolicy, TaskDraft};
    use crate::testing::SequentialIds;

    const OFFERED: &[&str] = &["sonnet", "opus", "haiku"];

    fn a_task(title: &str, description: &str) -> Task {
        let draft = ObjectiveDraft {
            project_id: ProjectId::from_string("project-1"),
            title: "Objective".to_owned(),
            tasks: vec![TaskDraft {
                key: "a".to_owned(),
                title: title.to_owned(),
                description: description.to_owned(),
                task_type: Default::default(),
                priority: Default::default(),
                depends_on: Vec::new(),
                assigned_agent_id: None,
                requirements: Vec::new(),
                outputs: Vec::new(),
                paths: Vec::new(),
                timeout_secs: None,
                model: None,
                retry_policy: RetryPolicy::default(),
            }],
            origin: None,
        };
        let ids = SequentialIds::new("id");
        let objective = Objective::plan(
            draft,
            &ids,
            Timestamp::from_unix_millis(1),
            &CorrelationId::generate(&ids),
        )
        .unwrap();
        objective.tasks()[0].clone()
    }

    fn inputs(automatic: bool) -> ModelInputs<'static> {
        ModelInputs {
            failover: None,
            task_model: None,
            automatic,
            default_model: "sonnet",
            earlier: None,
            offered: OFFERED,
            now: Timestamp::from_unix_millis(5),
        }
    }

    fn answered(answer: &str) -> RouterCall {
        RouterCall {
            answer: Ok(answer.to_owned()),
            latency_ms: 42,
        }
    }

    #[test]
    fn each_option_of_the_router_maps_to_the_runtime_model_it_names() {
        for (answer, model) in [("Opus", "opus"), ("Sonnet", "sonnet"), ("Haiku", "haiku")] {
            let decision = decide(inputs(true), || answered(answer));
            assert_eq!(decision.model, model);
            assert_eq!(decision.source, ModelSource::Router);
            assert_eq!(decision.router_answer.as_deref(), Some(answer));
            assert_eq!(decision.router_latency_ms, Some(42));
            assert_eq!(decision.fallback, None);
        }
        assert_eq!(
            model_from_answer(" haiku\n", OFFERED),
            Ok("haiku".to_owned())
        );
    }

    #[test]
    fn a_malformed_or_undeclared_answer_falls_back_to_the_default_model_with_its_code() {
        for (answer, code) in [
            ("", "router.invalid_answer"),
            ("Opus or Sonnet", "router.invalid_answer"),
            ("GPT", "router.invalid_answer"),
            ("{\"choice\":\"Opus\"}", "router.invalid_answer"),
        ] {
            let decision = decide(inputs(true), || answered(answer));
            assert_eq!(decision.model, "sonnet", "{answer:?}");
            assert_eq!(decision.source, ModelSource::Fallback);
            assert_eq!(decision.fallback.as_deref(), Some(code));
            assert_eq!(decision.router_answer.as_deref(), Some(answer));
        }
        let only_sonnet = ModelInputs {
            offered: &["sonnet"],
            ..inputs(true)
        };
        let decision = decide(only_sonnet, || answered("Opus"));
        assert_eq!(decision.fallback.as_deref(), Some("router.unknown_model"));
        assert_eq!(decision.model, "sonnet");
    }

    #[test]
    fn a_router_that_fails_times_out_or_is_missing_falls_back_with_its_code() {
        for (fallback, latency) in [
            (RouterFallback::Timeout, Some(42)),
            (RouterFallback::Unavailable, Some(42)),
            (RouterFallback::NotConfigured, None),
        ] {
            let decision = decide(inputs(true), || RouterCall {
                answer: Err(fallback),
                latency_ms: 42,
            });
            assert_eq!(decision.model, "sonnet");
            assert_eq!(decision.source, ModelSource::Fallback);
            assert_eq!(decision.fallback.as_deref(), Some(fallback.code()));
            assert_eq!(decision.router_latency_ms, latency);
            assert_eq!(decision.router_answer, None);
        }
    }

    #[test]
    fn a_failover_model_beats_the_task_model_and_asks_nothing() {
        let failover = ModelInputs {
            failover: Some("sonnet"),
            task_model: Some("opus"),
            ..inputs(true)
        };
        let decision = decide(failover, || panic!("the router is not asked"));
        assert_eq!(decision.model, "sonnet");
        assert_eq!(decision.source, ModelSource::Failover);
        assert!(!decision.source.is_automatic());
    }

    #[test]
    fn the_task_model_wins_and_off_means_the_default_model_without_asking() {
        let named = ModelInputs {
            task_model: Some("haiku"),
            ..inputs(true)
        };
        let decision = decide(named, || panic!("the router must not be asked"));
        assert_eq!(
            (decision.model.as_str(), decision.source),
            ("haiku", ModelSource::Task)
        );

        let named_off = ModelInputs {
            task_model: Some("opus"),
            ..inputs(false)
        };
        assert_eq!(decide(named_off, || panic!("not asked")).model, "opus");

        let off = ModelInputs {
            default_model: "haiku",
            ..inputs(false)
        };
        let decision = decide(off, || panic!("the router must not be asked"));
        assert_eq!(
            (decision.model.as_str(), decision.source),
            ("haiku", ModelSource::Default)
        );
        assert_eq!(decision.fallback, None);
    }

    #[test]
    fn a_retry_reuses_the_earlier_automatic_decision_without_a_second_call() {
        let first = decide(inputs(true), || answered("Opus"));
        let execution_id = ExecutionId::from_string("execution-1");
        let retry = ModelInputs {
            earlier: Some((&first, &execution_id)),
            now: Timestamp::from_unix_millis(9),
            ..inputs(true)
        };
        let decision = decide(retry, || panic!("one router call per Task"));
        assert_eq!(decision.model, "opus");
        assert_eq!(decision.source, ModelSource::Router);
        assert_eq!(decision.reused_from, Some(execution_id));
        assert_eq!(decision.decided_at, Timestamp::from_unix_millis(9));
    }

    #[test]
    fn the_request_is_the_benchmark_department_with_the_redacted_task_and_nothing_else() {
        let task = a_task("Fix login", "Use token sk-live-1234567890abcdef");
        let request = router_request(
            &task,
            &Redactor::new(["sk-live-1234567890abcdef".to_owned()]),
        );
        let department = &request[ROUTER_QUESTION];
        assert_eq!(request.as_object().unwrap().len(), 1);
        assert_eq!(department["type"], "choice");
        let instructions = department["instructions"].as_str().unwrap();
        assert!(instructions.starts_with("Fix login\n\nUse token "));
        assert!(!instructions.contains("sk-live-1234567890abcdef"));
        assert!(instructions.ends_with(QUESTION));
        let names: Vec<&str> = department["criteria"]
            .as_object()
            .unwrap()
            .keys()
            .map(String::as_str)
            .collect();
        assert_eq!(names.len(), 3);
        for name in ["Opus", "Sonnet", "Haiku"] {
            assert!(names.contains(&name));
        }

        let long = a_task("t", &"x".repeat(10_000));
        let instructions = router_request(&long, &Redactor::new([])).to_string();
        assert!(instructions.len() < MAX_ROUTER_TEXT_CHARS + 1_500);
    }

    #[test]
    fn model_names_are_short_lower_case_slugs() {
        for name in ["sonnet", "claude-opus-5-5", "gpt-5.1", "a_b"] {
            assert!(is_model_name(name), "{name}");
        }
        for name in ["", "Sonnet", "a b", "../x", &"a".repeat(65)] {
            assert!(!is_model_name(name), "{name}");
        }
    }

    #[test]
    fn a_decision_round_trips_and_an_old_one_reads_without_the_optional_fields() {
        let decision = decide(inputs(true), || answered("Haiku"));
        let json = serde_json::to_value(&decision).unwrap();
        assert_eq!(json["source"], "router");
        assert_eq!(
            serde_json::from_value::<ModelDecision>(json).unwrap(),
            decision
        );
        let minimal: ModelDecision = serde_json::from_value(json!({
            "model": "sonnet", "source": "default", "decided_at": 1
        }))
        .unwrap();
        assert_eq!(minimal.fallback, None);
    }
}
