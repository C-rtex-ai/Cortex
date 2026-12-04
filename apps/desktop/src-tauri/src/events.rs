//! Bridge from the Core's Event Bus to the window (ADR 0004 §"Evento").

use std::sync::Arc;

use cortex_application::{
    CortexApi, CortexError, ErrorCategory, Event, EventSubscriber, Subscription,
};
use tauri::{AppHandle, Emitter, Runtime};

use crate::dto::CortexEventDto;

/// Tauri event the UI listens to.
pub const EVENT_NAME: &str = "cortex://event";

/// The events the UI needs. The per-state events (`agent.ready`, ...) repeat
/// `agent.state_changed`, and session events are not UI state. The process
/// events say when the Processes view and an Agent's pid are stale. The MCP
/// events say when the authorization requests or the connected clients are
/// (ADR 0010). The task events say when the Objectives are stale (ADR 0011).
/// The hook events say when the latest runs of the Hooks screen are (ADR
/// 0016). The work events carry an Agent's phase and progress (ADR 0018).
/// The approval, settings, Objective flow and handoff events are the ones the
/// Approvals, Settings and Tasks views re-read on (S13.1, S16, sessão 05).
pub fn is_forwarded(event_type: &str) -> bool {
    matches!(
        event_type,
        "agent.created"
            | "agent.state_changed"
            | "agent.removed"
            | "agent.phase_changed"
            | "agent.progress_changed"
            | "agent.terminal_prompt"
            | "process.started"
            | "process.exited"
            | "process.crashed"
            | "process.killed"
            | "task.created"
            | "task.ready"
            | "task.started"
            | "task.completed"
            | "task.failed"
            | "task.cancelled"
            | "task.blocked"
            | "task.reassigned"
            | "task.integrated"
            | "handoff.published"
            | "objective.paused"
            | "objective.resumed"
            | "objective.cancelled"
            | "verification.started"
            | "verification.finished"
            | "approval.requested"
            | "approval.decided"
            | "group.posted"
            | "settings.changed"
            | "mcp.authorization_requested"
            | "mcp.authorization_decided"
            | "mcp.client_revoked"
            | "hook.executed"
            | "hook.failed"
            | "collaboration.changed"
            | "collaboration.woke"
            | "collaboration.wake_held"
            | "delegation.created"
            | "delegation.finished"
            | "message.sent"
            | "message.acked"
            | "message.expired"
            // A failed turn, classified, and the state of a project's code
            // graph (WIT-58).
            | "agent.error_reported"
            | "graph.status_changed"
    )
}

pub fn subscribe<R: Runtime>(api: &CortexApi, app: AppHandle<R>) -> Subscription {
    api.subscribe_events(Arc::new(Bridge { app }))
}

/// Runs inside the command that published the event, so it only emits: it
/// never calls the Core (which would wait for that command).
struct Bridge<R: Runtime> {
    app: AppHandle<R>,
}

impl<R: Runtime> EventSubscriber for Bridge<R> {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        if !is_forwarded(event.event_type) {
            return Ok(());
        }
        self.app
            .emit(EVENT_NAME, CortexEventDto::from(event))
            .map_err(|error| {
                CortexError::new(
                    "ipc.event_not_delivered",
                    ErrorCategory::Integration,
                    format!(
                        "Event {} could not be delivered to the window",
                        event.event_type
                    ),
                    &event.correlation_id,
                )
                .with_cause(error)
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn forwards_only_the_events_that_carry_ui_state() {
        for forwarded in [
            "agent.created",
            "agent.state_changed",
            "agent.removed",
            "agent.phase_changed",
            "agent.progress_changed",
            "agent.terminal_prompt",
            "process.started",
            "process.exited",
            "process.crashed",
            "process.killed",
            "task.created",
            "task.ready",
            "task.started",
            "task.completed",
            "task.failed",
            "task.cancelled",
            "task.blocked",
            "task.reassigned",
            "task.integrated",
            "handoff.published",
            "objective.paused",
            "objective.resumed",
            "objective.cancelled",
            "verification.started",
            "verification.finished",
            "approval.requested",
            "approval.decided",
            "settings.changed",
            "mcp.authorization_requested",
            "mcp.authorization_decided",
            "mcp.client_revoked",
            "collaboration.changed",
            "collaboration.woke",
            "collaboration.wake_held",
            "delegation.created",
            "delegation.finished",
            "message.sent",
            "message.acked",
            "message.expired",
            "agent.error_reported",
            "graph.status_changed",
        ] {
            assert!(is_forwarded(forwarded), "{forwarded}");
        }
        for ignored in [
            "agent.starting",
            "agent.ready",
            "agent.stopping",
            "agent.stopped",
            "agent.failed",
            "agent.crashed",
            "session.opened",
            "session.closed",
            "process.orphan_detected",
            "core.ready",
        ] {
            assert!(!is_forwarded(ignored), "{ignored}");
        }
    }
}
