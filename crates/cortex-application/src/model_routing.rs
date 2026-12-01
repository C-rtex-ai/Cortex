//! The model of each attempt's turn (S13.1, ADR 0030), decided by
//! [`cortex_domain::model_routing::decide`] at the turn boundary, after the
//! claim and before the Task is sent: the Task's own model, else the Default
//! Model with Automatic Decisions off, else an earlier attempt's automatic
//! decision, else one bounded call to the local router. Only a runtime that
//! declares `model_switching` gets one; the others keep their own model.

use std::sync::mpsc;
use std::sync::{Arc, Weak};
use std::time::{Duration, Instant};

use cortex_domain::ids::{CorrelationId, ExecutionId, TaskId};
use cortex_domain::model_routing::{
    self, ModelDecision, ModelInputs, RouterCall, RouterFallback, router_request,
};
use cortex_domain::ports::{ClockPort, LogLevel, LogPort, LogRecord, ModelRouterPort};
use cortex_domain::redaction::Redactor;
use cortex_domain::runtime::{AgentRuntime, ModelOptions};
use cortex_domain::task::{Objective, Task};

use crate::CortexApi;
use crate::settings::{SettingsBoard, on_off};
use crate::threads::os_thread;

const MODULE: &str = "application.model_routing";

pub(crate) struct ModelRouting {
    pub(crate) router: Arc<dyn ModelRouterPort>,
    pub(crate) settings: Arc<SettingsBoard>,
    pub(crate) clock: Arc<dyn ClockPort>,
    pub(crate) log: Arc<dyn LogPort>,
    /// For the redactor of the router's request: the secrets Cortex knows.
    pub(crate) api: Weak<CortexApi>,
}

impl ModelRouting {
    /// The model of the attempt `execution_id` of `task_id` on `runtime`;
    /// `None` when the runtime does not switch models. Blocks for the router
    /// at most its timeout, and only for the first automatic attempt of the
    /// Task.
    ///
    /// shortcut: the router is asked on the dispatcher's thread, so a slow
    /// answer holds back the other instructions of the round for up to the
    /// router's timeout; move it to a worker if routing many Tasks at once.
    pub(crate) fn decide(
        &self,
        objective: &Objective,
        task_id: &TaskId,
        execution_id: &ExecutionId,
        runtime: &dyn AgentRuntime,
        correlation_id: &CorrelationId,
    ) -> Option<ModelDecision> {
        if !runtime.capabilities().model_switching {
            return None;
        }
        let task = objective.task(task_id)?;
        let offered: Vec<&str> = match runtime.models().options {
            ModelOptions::Fixed(names) => names.to_vec(),
            ModelOptions::None | ModelOptions::Listed(_) => Vec::new(),
        };
        let settings = self.settings.current();
        let executions = objective.executions_of(task_id);
        let earlier = executions
            .iter()
            .rev()
            .filter(|execution| execution.execution_id() != execution_id)
            .find_map(|execution| {
                execution
                    .model()
                    .filter(|decision| decision.source.is_automatic())
                    .map(|decision| (decision, execution.execution_id()))
            });
        // After a limit, the model its fallback chose for this runtime (WIT-58).
        let failover = task
            .fallback()
            .filter(|fallback| fallback.runtime_id.as_ref() == Some(runtime.runtime_id()))
            .and_then(|fallback| fallback.model.as_deref())
            .filter(|model| offered.contains(model));
        let decision = model_routing::decide(
            ModelInputs {
                failover,
                task_model: task.model(),
                automatic: settings.automatic_decisions,
                default_model: &settings.default_model,
                earlier,
                offered: &offered,
                now: self.clock.now(),
            },
            || self.ask(task, correlation_id),
        );
        let mut record = LogRecord::new(
            LogLevel::Info,
            MODULE,
            "orchestrator.model_decided",
            correlation_id,
        )
        .field("task_id", task_id.as_str())
        .field("execution_id", execution_id.as_str())
        .field("model", decision.model.clone())
        .field("source", decision.source.as_str())
        .field("automatic_decisions", on_off(settings.automatic_decisions));
        if let Some(fallback) = &decision.fallback {
            record = record.field("fallback", fallback.clone());
        }
        if let Some(latency) = decision.router_latency_ms {
            record = record.field("latency_ms", u32::try_from(latency).unwrap_or(u32::MAX));
        }
        self.log.log(record);
        Some(decision)
    }

    /// One call to the router, bounded by its timeout on a thread of its
    /// own: an answer that comes later is dropped.
    fn ask(&self, task: &Task, correlation_id: &CorrelationId) -> RouterCall {
        let started = Instant::now();
        let answer = if self.router.status().state == "not_configured" {
            Err(RouterFallback::NotConfigured)
        } else {
            let redactor = self
                .api
                .upgrade()
                .map_or_else(|| Redactor::new([]), |api| api.redactor());
            self.bounded(router_request(task, &redactor), correlation_id)
        };
        RouterCall {
            answer,
            latency_ms: u64::try_from(started.elapsed().as_millis()).unwrap_or(u64::MAX),
        }
    }

    fn bounded(
        &self,
        request: serde_json::Value,
        correlation_id: &CorrelationId,
    ) -> Result<String, RouterFallback> {
        let (sender, receiver) = mpsc::channel();
        let router = Arc::clone(&self.router);
        let call_id = correlation_id.clone();
        let started = os_thread(
            "cortex-model-router",
            Box::new(move || {
                // The receiver is gone after a timeout: nobody waits anymore.
                let _ = sender.send(router.route(&request, &call_id));
            }),
        );
        if started.is_err() {
            return Err(RouterFallback::Unavailable);
        }
        match receiver.recv_timeout(self.router.timeout().max(Duration::from_millis(1))) {
            Ok(Ok(answer)) => Ok(answer),
            Ok(Err(error)) if error.code() == "router.not_configured" => {
                Err(RouterFallback::NotConfigured)
            }
            Ok(Err(error)) => {
                self.log.log(
                    LogRecord::new(LogLevel::Warn, MODULE, "router.failed", correlation_id)
                        .field("code", error.code())
                        .field("message", error.message().to_owned()),
                );
                Err(RouterFallback::Unavailable)
            }
            Err(_) => Err(RouterFallback::Timeout),
        }
    }
}

#[cfg(test)]
mod tests;
