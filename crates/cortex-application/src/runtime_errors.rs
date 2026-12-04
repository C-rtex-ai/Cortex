//! Failed turns (WIT-58, ADR 0057): each one is classified, reported at once
//! as the `agent.error_reported` fact and as a notice to the project's
//! coordinator, and, after a limit or a refused credential, its Task goes to
//! another model of the same runtime, else to an Agent of another runtime.
//! The decision is the pure `runtime_error::plan`; this module only gathers
//! what it needs (the Task's Executions, the project's Workers and the models
//! each runtime switches between) and acts on it.

use std::collections::BTreeMap;

use serde_json::json;

use cortex_domain::agent::{AgentRole, InteractionMode};
use cortex_domain::event::{Event, event_types};
use cortex_domain::ids::{AgentId, CorrelationId, ExecutionId, ProjectId, RuntimeId, TaskId};
use cortex_domain::lifecycle::AgentState;
use cortex_domain::message::MessageKind;
use cortex_domain::ports::{LogLevel, LogRecord};
use cortex_domain::runtime::ModelOptions;
use cortex_domain::runtime_error::{self, Fallback, Offer, Plan, Recovery, RuntimeErrorKind};
use cortex_domain::task::{AttemptEnd, AttemptOutcome, Cause, FailureClass};

use crate::orchestration::Orchestration;

const SOURCE: &str = "application.runtime_errors";
/// The recovery of a failure another account of the runtime takes over.
const SWITCH_ACCOUNT: &str = "switch_account";

/// How a failed turn ends its attempt, and what the Core does next.
pub(crate) struct FailedTurn {
    pub(crate) end: AttemptEnd,
    pub(crate) fallback: Option<Fallback>,
    /// `retry`, `switch_model`, `switch_account`, `other_runtime`,
    /// `await_runtime` or `none`.
    pub(crate) recovery: &'static str,
    pub(crate) next_model: Option<String>,
    /// Why nothing can take the Task, when nothing can.
    pub(crate) note: Option<String>,
    pub(crate) model: Option<String>,
    pub(crate) task_id: Option<TaskId>,
    pub(crate) project_id: Option<ProjectId>,
}

/// The kind of the failed turn `event` reports: the classification the
/// Session put in it, else one made here from its cause and message.
pub(crate) fn kind_of(event: &Event) -> RuntimeErrorKind {
    let text = |field: &str| event.payload.get(field).and_then(|value| value.as_str());
    text("error_kind")
        .and_then(RuntimeErrorKind::parse)
        .unwrap_or_else(|| {
            runtime_error::classify(
                text("cause").unwrap_or("runtime_error"),
                text("message").unwrap_or_default(),
            )
            .kind
        })
}

/// The models `runtime` switches between, as the model of a turn may use
/// them; empty when it keeps its own model.
fn models_of(orchestration: &Orchestration, runtime_id: &RuntimeId) -> Vec<&'static str> {
    orchestration
        .runtimes
        .runtime(runtime_id)
        .filter(|runtime| runtime.capabilities().model_switching)
        .map(|runtime| match runtime.models().options {
            ModelOptions::Fixed(names) => names.to_vec(),
            ModelOptions::None | ModelOptions::Listed(_) => Vec::new(),
        })
        .unwrap_or_default()
}

impl Orchestration {
    /// Tells the accounts a turn of `agent_id` failed with `kind`; what happens
    /// next, in words, when another account takes the Agent.
    fn account_failed(
        &self,
        agent_id: &AgentId,
        runtime_id: &RuntimeId,
        kind: RuntimeErrorKind,
        correlation_id: &CorrelationId,
    ) -> Option<String> {
        let agents = self.agents.list(correlation_id).ok()?;
        self.accounts
            .failed(
                agent_id,
                runtime_id,
                kind,
                &agents,
                self.clock.now(),
                correlation_id,
            )
            .unwrap_or_else(|error| {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        SOURCE,
                        "runtime_error.account_not_recorded",
                        correlation_id,
                    )
                    .field("agent_id", agent_id.as_str())
                    .field("code", error.code()),
                );
                None
            })
    }

    /// How the attempt `execution_id`, whose turn failed with `kind` and
    /// `message`, ends.
    pub(crate) fn failed_turn(
        &self,
        execution_id: &ExecutionId,
        kind: RuntimeErrorKind,
        message: &str,
        correlation_id: &CorrelationId,
    ) -> FailedTurn {
        let ended = |code: String, text: String, class: FailureClass| AttemptEnd {
            outcome: AttemptOutcome::Failed,
            cause: Some(Cause::new(code, text)),
            failure_class: Some(class),
            result: None,
        };
        let mut turn = FailedTurn {
            end: ended(
                kind.cause_code(),
                message.to_owned(),
                FailureClass::Retryable,
            ),
            fallback: None,
            recovery: "retry",
            next_model: None,
            note: None,
            model: None,
            task_id: None,
            project_id: None,
        };
        // A plain retry or an interrupt ends the attempt at once, as before:
        // the Task, model and project of the report are read after it.
        match kind.recovery() {
            // Nothing in Cortex interrupts the turn of a running attempt
            // except its cancellation, which already ended it.
            Recovery::None => {
                turn.end = ended(
                    kind.cause_code(),
                    message.to_owned(),
                    FailureClass::UserActionRequired,
                );
                turn.recovery = "none";
                return turn;
            }
            Recovery::Retry => return turn,
            Recovery::OtherModel | Recovery::OtherRuntime => {}
        }
        let objective = self
            .orchestrator
            .list(correlation_id)
            .ok()
            .and_then(|objectives| {
                objectives
                    .into_iter()
                    .find(|objective| objective.execution(execution_id).is_some())
            });
        let execution = objective
            .as_ref()
            .and_then(|objective| objective.execution(execution_id));
        turn.model = execution.and_then(|execution| execution.model().map(|d| d.model.clone()));
        turn.task_id = execution.map(|execution| execution.task_id().clone());
        turn.project_id = objective
            .as_ref()
            .map(|objective| objective.project_id().clone());
        let (Some(objective), Some(execution)) = (objective.as_ref(), execution) else {
            return turn;
        };
        let Some(task) = objective.task(execution.task_id()) else {
            return turn;
        };
        // With another account of the same runtime free, the Task stays where
        // it is and the Agent moves to that account (ADR 0059).
        if let Some(note) = self.account_failed(
            execution.agent_id(),
            execution.runtime_id(),
            kind,
            correlation_id,
        ) {
            turn.recovery = SWITCH_ACCOUNT;
            turn.note = Some(note);
            return turn;
        }
        // The runtimes the project can run the Task on now: its live Workers
        // (only the assigned one for an assigned Task) and the failed one.
        let agents = self.agents.list(correlation_id).unwrap_or_default();
        let mut workers: BTreeMap<RuntimeId, usize> = BTreeMap::new();
        workers.insert(execution.runtime_id().clone(), 0);
        for agent in agents.iter().filter(|agent| {
            agent.role() == AgentRole::Worker
                && agent.project_id() == task.project_id()
                && agent.interaction() == InteractionMode::Structured
                && matches!(
                    agent.state(),
                    AgentState::Starting | AgentState::Ready | AgentState::Busy
                )
                && task
                    .assigned_agent_id()
                    .is_none_or(|assigned| assigned == agent.agent_id())
        }) {
            *workers.entry(agent.runtime_id().clone()).or_insert(0) += 1;
        }
        let offers: Vec<Offer<'_>> = workers
            .iter()
            .map(|(runtime_id, count)| Offer {
                runtime_id,
                workers: *count,
                models: models_of(self, runtime_id),
            })
            .collect();
        let earlier = objective.executions_of(execution.task_id());
        let now = self.clock.now();
        match runtime_error::plan(kind, execution, &earlier, &offers) {
            Plan::SwitchModel {
                model,
                avoid_runtimes,
            } => {
                turn.fallback = Some(Fallback {
                    error: kind,
                    agent_id: Some(execution.agent_id().clone()),
                    runtime_id: Some(execution.runtime_id().clone()),
                    model: Some(model.clone()),
                    avoid_runtimes,
                    decided_at: now,
                });
                turn.recovery = "switch_model";
                turn.next_model = Some(model);
            }
            Plan::OtherRuntime {
                avoid_runtimes,
                waiting,
            } => {
                turn.fallback = Some(Fallback {
                    error: kind,
                    agent_id: None,
                    runtime_id: None,
                    model: None,
                    avoid_runtimes,
                    decided_at: now,
                });
                // With no agent of another runtime, the Task waits READY
                // (the Router excludes the avoided runtime) instead of failing:
                // an orchestrator or the person can add one (WIT-58).
                if waiting {
                    turn.recovery = "await_runtime";
                    turn.note = Some(runtime_error::waiting_note(kind, execution));
                } else {
                    turn.recovery = "other_runtime";
                }
            }
            Plan::NoAlternative { code, message: why } => {
                turn.end = ended(
                    code.to_owned(),
                    format!("{why}. The runtime said: {message}"),
                    FailureClass::UserActionRequired,
                );
                turn.recovery = "none";
                turn.note = Some(why);
            }
        }
        turn
    }

    /// Reports the failed turn `event` at once: the `agent.error_reported`
    /// fact (the UI and every subscriber read it) and, when the project has a
    /// coordinator other than the Agent that failed, a notice in its inbox.
    /// A report that cannot be made is logged, never retried.
    pub(crate) fn report_failure(
        &self,
        event: &Event,
        kind: RuntimeErrorKind,
        turn: Option<&FailedTurn>,
    ) {
        let Some(api) = self.api.upgrade() else {
            return;
        };
        let text = |field: &str| event.payload.get(field).and_then(|value| value.as_str());
        let Some(agent_id) = text("agent_id").map(AgentId::from_string) else {
            return;
        };
        let correlation_id = &event.correlation_id;
        let agents = self.agents.list(correlation_id).unwrap_or_default();
        // The attempt's Task, model and project, read after it ended.
        let found = turn
            .filter(|turn| turn.task_id.is_none())
            .and_then(|_| text("execution_id"))
            .and_then(|execution_id| {
                let execution_id = ExecutionId::from_string(execution_id);
                self.orchestrator
                    .list(correlation_id)
                    .ok()?
                    .into_iter()
                    .find_map(|objective| {
                        let execution = objective.execution(&execution_id)?;
                        Some((
                            execution.model().map(|decision| decision.model.clone()),
                            execution.task_id().clone(),
                            objective.project_id().clone(),
                        ))
                    })
            });
        let project_id = turn
            .and_then(|turn| turn.project_id.clone())
            .or_else(|| found.as_ref().map(|(_, _, project_id)| project_id.clone()))
            .or_else(|| {
                agents
                    .iter()
                    .find(|agent| *agent.agent_id() == agent_id)
                    .map(|agent| agent.project_id().clone())
            });
        let runtime_id = text("runtime_id").unwrap_or_default();
        // A turn outside any Task moves its Agent off a spent account too.
        let moved = match turn {
            Some(_) => None,
            None => RuntimeId::parse(runtime_id, correlation_id)
                .ok()
                .and_then(|runtime| self.account_failed(&agent_id, &runtime, kind, correlation_id)),
        };
        let mut payload = json!({
            "agent_id": agent_id.as_str(),
            "runtime_id": runtime_id,
            "session_id": text("session_id"),
            "error_kind": kind.as_str(),
            "retryable": kind.retryable(),
            "message": text("message").unwrap_or_default(),
            "occurred_at": event.timestamp.to_rfc3339(),
            "recovery": turn.map_or("none", |turn| turn.recovery),
        });
        if let Some(note) = moved {
            payload["recovery"] = json!(SWITCH_ACCOUNT);
            payload["note"] = json!(note);
        }
        if let Some(provider) = provider_of(runtime_id) {
            payload["provider"] = json!(provider);
        }
        for field in ["http_status", "provider_code", "execution_id"] {
            if let Some(value) = event.payload.get(field) {
                payload[field] = value.clone();
            }
        }
        if let Some(project_id) = &project_id {
            payload["project_id"] = json!(project_id.as_str());
        }
        if let Some(turn) = turn {
            let model = turn
                .model
                .as_deref()
                .or_else(|| found.as_ref().and_then(|(model, _, _)| model.as_deref()));
            let task_id = turn
                .task_id
                .as_ref()
                .or_else(|| found.as_ref().map(|(_, task_id, _)| task_id));
            for (field, value) in [
                ("model", model),
                ("task_id", task_id.map(TaskId::as_str)),
                ("next_model", turn.next_model.as_deref()),
                ("note", turn.note.as_deref()),
            ] {
                if let Some(value) = value {
                    payload[field] = json!(value);
                }
            }
        }
        api.publish(
            event_types::AGENT_ERROR_REPORTED,
            SOURCE,
            correlation_id,
            payload.clone(),
        );
        let Some(project_id) = project_id else {
            return;
        };
        let mut coordinators = agents.iter().filter(|agent| {
            agent.project_id() == &project_id && agent.role() == AgentRole::Orchestrator
        });
        let (Some(coordinator), None) = (coordinators.next(), coordinators.next()) else {
            return;
        };
        if *coordinator.agent_id() == agent_id {
            return;
        }
        let body = notice(&payload);
        if let Err(error) = api.post_core_message(
            &project_id,
            coordinator.agent_id(),
            MessageKind::Status,
            body,
            Some(format!("runtime-error:{}", event.event_id.as_str())),
            correlation_id,
        ) {
            self.log.log(
                LogRecord::new(
                    LogLevel::Warn,
                    SOURCE,
                    "runtime_error.notice_failed",
                    correlation_id,
                )
                .field("agent_id", agent_id.as_str())
                .field("code", error.code()),
            );
        }
    }
}

/// The provider behind a runtime whose CLI talks to one provider only.
fn provider_of(runtime_id: &str) -> Option<&'static str> {
    match runtime_id {
        "claude-code" => Some("anthropic"),
        "codex" => Some("openai"),
        "antigravity" => Some("google"),
        "cursor" => Some("cursor"),
        _ => None,
    }
}

/// The coordinator's notice: what failed, where, and what Cortex does next.
fn notice(payload: &serde_json::Value) -> String {
    let field = |name: &str| payload.get(name).and_then(|value| value.as_str());
    let mut text = format!(
        "Runtime error: agent {} on {} failed with {}",
        field("agent_id").unwrap_or("?"),
        field("runtime_id").unwrap_or("?"),
        field("error_kind").unwrap_or("unknown"),
    );
    if let Some(status) = payload
        .get("http_status")
        .and_then(serde_json::Value::as_u64)
    {
        text.push_str(&format!(" (HTTP {status})"));
    }
    if let Some(model) = field("model") {
        text.push_str(&format!(", model {model}"));
    }
    if let Some(task) = field("task_id") {
        text.push_str(&format!(", task {task}"));
    }
    text.push_str(&match (field("recovery"), field("next_model")) {
        (Some("switch_model"), Some(model)) => {
            format!(". Cortex retries it on model {model} of the same agent.")
        }
        (Some(SWITCH_ACCOUNT), _) => format!(
            ". Cortex retries it: {}.",
            field("note").unwrap_or("the agent moves to another account")
        ),
        (Some("other_runtime"), _) => {
            ". Cortex moves the task to an agent of another runtime.".to_owned()
        }
        (Some("await_runtime"), _) => format!(
            ". The task waits: {}. Do not create another objective for it.",
            field("note").unwrap_or("no agent of another runtime exists")
        ),
        (Some("retry"), _) => ". Cortex retries it under the task's retry policy.".to_owned(),
        _ => match field("note") {
            Some(note) => format!(". No fallback: {note}."),
            None => ". Nothing is retried automatically.".to_owned(),
        },
    });
    text.push_str(&format!(
        "\nRuntime message: {}",
        field("message").unwrap_or_default()
    ));
    text
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_notice_says_what_failed_and_what_cortex_does_next() {
        let switch = json!({
            "agent_id": "a1", "runtime_id": "claude-code", "error_kind": "rate_limited",
            "http_status": 429, "model": "opus", "task_id": "t1",
            "recovery": "switch_model", "next_model": "sonnet", "message": "API Error: 429",
        });
        let text = notice(&switch);
        assert!(text.contains("rate_limited (HTTP 429), model opus, task t1"));
        assert!(text.contains("model sonnet of the same agent"));
        let none = json!({
            "agent_id": "a1", "runtime_id": "codex", "error_kind": "authentication",
            "recovery": "none", "note": "no other runtime", "message": "401",
        });
        assert!(notice(&none).contains("No fallback: no other runtime."));
    }

    #[test]
    fn single_provider_runtimes_name_their_provider_and_others_none() {
        assert_eq!(provider_of("claude-code"), Some("anthropic"));
        assert_eq!(provider_of("opencode"), None);
    }
}
