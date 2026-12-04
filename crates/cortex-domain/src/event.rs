//! Events published on the Event Bus (Plan §18) and the single catalog of
//! their type names.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use serde_json::Value;

use crate::error::CortexError;
use crate::ids::{CorrelationId, EventId};
use crate::lifecycle::AgentState;
use crate::ports::EventBusPort;
use crate::time::Timestamp;

/// Fact that already happened, published for any number of subscribers. The
/// `payload` carries the fields specific to `event_type`.
#[derive(Debug, Clone)]
pub struct Event {
    pub event_id: EventId,
    pub event_type: &'static str,
    pub timestamp: Timestamp,
    /// Component that published the event.
    pub source: &'static str,
    pub correlation_id: CorrelationId,
    pub payload: Value,
}

/// Receives events synchronously, on the publisher's thread. Returning `Err`
/// is reported by the bus and never reaches the publisher or the other
/// subscribers.
pub trait EventSubscriber: Send + Sync {
    fn on_event(&self, event: &Event) -> Result<(), CortexError>;
}

impl<F> EventSubscriber for F
where
    F: Fn(&Event) -> Result<(), CortexError> + Send + Sync,
{
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        self(event)
    }
}

/// Handle of an active subscription. Dropping it unsubscribes, exactly once.
#[must_use = "dropping the subscription cancels it"]
pub struct Subscription {
    cancel: Option<Box<dyn FnOnce() + Send + Sync>>,
}

impl Subscription {
    pub fn new(cancel: impl FnOnce() + Send + Sync + 'static) -> Self {
        Self {
            cancel: Some(Box::new(cancel)),
        }
    }
}

impl Drop for Subscription {
    fn drop(&mut self) {
        if let Some(cancel) = self.cancel.take() {
            cancel();
        }
    }
}

/// Every `agent.*`, `task.*`, `objective.*`, `session.*`, `process.*`,
/// `runtime.*`, `core.*`, `mcp.*`, `skill.*`, `hook.*` and `message.*` event
/// type the Core emits (Plan §18.2), the only place that spells them out. The
/// V1.0 catalog has no formal versioning.
pub mod event_types {
    pub const CORE_READY: &str = "core.ready";
    pub const CORE_SHUTDOWN_STARTED: &str = "core.shutdown_started";
    pub const CORE_RECOVERY_COMPLETED: &str = "core.recovery_completed";
    pub const AGENT_CREATED: &str = "agent.created";
    pub const AGENT_STATE_CHANGED: &str = "agent.state_changed";
    pub const AGENT_STARTING: &str = "agent.starting";
    pub const AGENT_READY: &str = "agent.ready";
    /// The Agent took the attempt of a Task (TODO 8.4).
    pub const AGENT_BUSY: &str = "agent.busy";
    pub const AGENT_PAUSED: &str = "agent.paused";
    pub const AGENT_STOPPING: &str = "agent.stopping";
    pub const AGENT_STOPPED: &str = "agent.stopped";
    pub const AGENT_FAILED: &str = "agent.failed";
    pub const AGENT_CRASHED: &str = "agent.crashed";
    pub const AGENT_REMOVED: &str = "agent.removed";
    /// The work phase of the Agent's current turn changed (ADR 0018); the
    /// payload carries `from`, `to`, the `reason` and the whole snapshot.
    pub const AGENT_PHASE_CHANGED: &str = "agent.phase_changed";
    /// The progress of the runtime's own plan changed (ADR 0018).
    pub const AGENT_PROGRESS_CHANGED: &str = "agent.progress_changed";
    /// The terminal of the Agent's session asks the user something before
    /// the CLI takes input (`prompt`), or no longer does (`null`) (QA-001).
    pub const AGENT_TERMINAL_PROMPT: &str = "agent.terminal_prompt";
    /// One per transition of the Task Lifecycle (TODO 8.2), named after the
    /// state the Task entered; `task.created` comes with the Objective.
    pub const TASK_CREATED: &str = "task.created";
    pub const TASK_READY: &str = "task.ready";
    pub const TASK_STARTED: &str = "task.started";
    pub const TASK_COMPLETED: &str = "task.completed";
    pub const TASK_FAILED: &str = "task.failed";
    pub const TASK_CANCELLED: &str = "task.cancelled";
    /// The Task cannot go on without a person (ADR 0020): its turn ended
    /// without evidence, or its verification failed past the retry policy.
    pub const TASK_BLOCKED: &str = "task.blocked";
    /// The verification of an attempt began (`PENDING`) or ended on its own
    /// (ADR 0020); the payload never carries its output nor its command line.
    pub const VERIFICATION_STARTED: &str = "verification.started";
    pub const VERIFICATION_FINISHED: &str = "verification.finished";
    /// The handoff of an approved attempt was published (S10, ADR 0026); the
    /// payload counts its artifacts and never names a path nor a digest.
    pub const HANDOFF_PUBLISHED: &str = "handoff.published";
    /// A person brought the result of a Task's workspace into the project
    /// folder (S11, ADR 0027); the payload names the commit and counts files,
    /// never a path.
    pub const TASK_INTEGRATED: &str = "task.integrated";
    /// A person moved a Task to another Agent (S15, ADR 0033); the payload
    /// names the Agents it left and went to, and the attempt that came before.
    pub const TASK_REASSIGNED: &str = "task.reassigned";
    /// A person decided about the flow of a whole Objective (S15, ADR 0033).
    /// Each carries `objective_id`, `generation` (which only grows: discard an
    /// event no newer than the snapshot), a stable `reason` and `decided_by`;
    /// the person's own words stay in the Objective, never in an event.
    /// `objective.paused` also carries the `policy`, and it and
    /// `objective.cancelled` the `interrupted` attempts.
    pub const OBJECTIVE_PAUSED: &str = "objective.paused";
    pub const OBJECTIVE_RESUMED: &str = "objective.resumed";
    pub const OBJECTIVE_CANCELLED: &str = "objective.cancelled";
    /// The Router chose who runs an attempt of a Task (TODO 12.5), published
    /// just before the `task.started` of that attempt.
    pub const ROUTING_DECISION: &str = "routing.decision";
    pub const SESSION_OPENED: &str = "session.opened";
    pub const SESSION_CLOSED: &str = "session.closed";
    pub const SESSION_LOST: &str = "session.lost";
    /// A turn of the session ended with a result (ADR 0009); there is no
    /// `agent.completed` (Plan §18.2).
    pub const SESSION_TURN_COMPLETED: &str = "session.turn_completed";
    pub const SESSION_TURN_FAILED: &str = "session.turn_failed";
    /// A failed turn, classified (WIT-58, ADR 0057): its `error_kind`, the
    /// HTTP status and provider code when the runtime's text names them, the
    /// model and Task when known, and what the Core does next (`recovery`:
    /// `retry`, `switch_model`, `other_runtime` or `none`).
    pub const AGENT_ERROR_REPORTED: &str = "agent.error_reported";
    /// A project's code graph changed state (WIT-58, ADR 0057): queued,
    /// running, ready, failed or the tool missing, with its counts.
    pub const GRAPH_STATUS_CHANGED: &str = "graph.status_changed";
    pub const PROCESS_STARTED: &str = "process.started";
    pub const PROCESS_EXITED: &str = "process.exited";
    pub const PROCESS_CRASHED: &str = "process.crashed";
    pub const PROCESS_KILLED: &str = "process.killed";
    pub const PROCESS_ORPHAN_DETECTED: &str = "process.orphan_detected";
    pub const RUNTIME_HEALTH_CHANGED: &str = "runtime.health_changed";
    /// A remote MCP client asked to be authorized and waits for the user's
    /// decision in the Cortex window (ADR 0010).
    pub const MCP_AUTHORIZATION_REQUESTED: &str = "mcp.authorization_requested";
    pub const MCP_AUTHORIZATION_DECIDED: &str = "mcp.authorization_decided";
    pub const MCP_CLIENT_REVOKED: &str = "mcp.client_revoked";
    /// A skill was enabled or disabled (TODO 10.4); its definition is kept.
    pub const SKILL_CHANGED: &str = "skill.changed";
    /// A hook ran its action (TODO 11.2), with its duration and result. No
    /// hook may name a `hook.*` event as its trigger, so these never start
    /// another hook.
    pub const HOOK_EXECUTED: &str = "hook.executed";
    /// A triggered hook did not complete: refused by the recursion guard,
    /// timed out, failed, panicked or dropped, with the reason.
    pub const HOOK_FAILED: &str = "hook.failed";
    /// The Message Bus (ADR 0025) stored a message for its recipient. Facts
    /// about a message never carry its body; the message is its own object.
    pub const MESSAGE_SENT: &str = "message.sent";
    /// The bus refused a message, with the code of the reason.
    pub const MESSAGE_REJECTED: &str = "message.rejected";
    pub const MESSAGE_ACKED: &str = "message.acked";
    /// A message reached its TTL before its recipient acknowledged it.
    pub const MESSAGE_EXPIRED: &str = "message.expired";
    /// The main group (WIT-47) stored a post: sequence and author, never the
    /// text; a window reads the posts after its cursor.
    pub const GROUP_POSTED: &str = "group.posted";
    /// A plan proposal (ADR 0031) changed: its revision exists, was replaced
    /// by an edit, was approved into an Objective or was rejected. Facts
    /// carry ids and the actor, never the plan's text.
    pub const PROPOSAL_CREATED: &str = "proposal.created";
    pub const PROPOSAL_EDITED: &str = "proposal.edited";
    pub const PROPOSAL_APPROVED: &str = "proposal.approved";
    pub const PROPOSAL_REJECTED: &str = "proposal.rejected";
    /// A person turned the collaboration of a project on or off (WIT-22, ADR
    /// 0037); the payload names the project and the new state.
    pub const COLLABORATION_CHANGED: &str = "collaboration.changed";
    /// An Agent asked another to do a Task (`delegation.created`), and the
    /// outcome reached the requester's inbox (`delegation.finished`). Facts
    /// carry ids and the outcome's state, never the instruction nor the result.
    pub const DELEGATION_CREATED: &str = "delegation.created";
    pub const DELEGATION_FINISHED: &str = "delegation.finished";
    /// Cortex started a turn on an idle Agent to tell it of its inbox
    /// (`collaboration.woke`), or held that back and said why
    /// (`collaboration.wake_held`).
    pub const COLLABORATION_WOKE: &str = "collaboration.woke";
    pub const COLLABORATION_WAKE_HELD: &str = "collaboration.wake_held";
}

/// Events an owner committed and has not delivered yet (Plan §18.5). The owner
/// pushes the events of a mutation while it still holds its own lock, so the
/// queue holds them in commit order, and flushes after releasing that lock.
/// The first thread to find the outbox idle delivers until it is empty, never
/// under a lock. A subscriber may therefore call back into the owner: its
/// mutation only queues events, which the delivery in progress hands out
/// afterwards, still in commit order. A flush whose events another thread is
/// delivering returns before they reach the subscribers.
#[derive(Default)]
pub(crate) struct Outbox(Mutex<OutboxState>);

#[derive(Default)]
struct OutboxState {
    queue: VecDeque<Event>,
    /// Set while a thread is draining the queue.
    delivering: bool,
}

impl Outbox {
    pub(crate) fn push(&self, event: Event) {
        lock(&self.0).queue.push_back(event);
    }

    /// Delivers the queued events unless another frame, on this or another
    /// thread, is already delivering them: that one reaches the new events
    /// before it stops.
    pub(crate) fn flush(&self, bus: &dyn EventBusPort) {
        let Some(mut delivery) = Delivery::start(&self.0) else {
            return;
        };
        while let Some(event) = delivery.next_event() {
            bus.publish(event);
        }
    }
}

/// The right to deliver the outbox, held by one frame at a time. It is given
/// up in the same critical section that sees the queue empty, so no event
/// queued meanwhile is left without a deliverer, and also when dropped early,
/// so a panic in `publish` cannot leave the outbox permanently "delivering".
struct Delivery<'a> {
    state: &'a Mutex<OutboxState>,
    finished: bool,
}

impl<'a> Delivery<'a> {
    fn start(state: &'a Mutex<OutboxState>) -> Option<Self> {
        let mut current = lock(state);
        if current.delivering {
            return None;
        }
        current.delivering = true;
        Some(Self {
            state,
            finished: false,
        })
    }

    fn next_event(&mut self) -> Option<Event> {
        let mut current = lock(self.state);
        let event = current.queue.pop_front();
        if event.is_none() {
            current.delivering = false;
            self.finished = true;
        }
        event
    }
}

impl Drop for Delivery<'_> {
    fn drop(&mut self) {
        if !self.finished {
            lock(self.state).delivering = false;
        }
    }
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
    mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Event type announcing that an Agent entered `state`. `Created` is only
/// reachable through creation: no transition leads into it.
pub fn agent_state_event_type(state: AgentState) -> &'static str {
    match state {
        AgentState::Created => event_types::AGENT_CREATED,
        AgentState::Starting => event_types::AGENT_STARTING,
        AgentState::Ready => event_types::AGENT_READY,
        AgentState::Busy => event_types::AGENT_BUSY,
        AgentState::Paused => event_types::AGENT_PAUSED,
        AgentState::Stopping => event_types::AGENT_STOPPING,
        AgentState::Stopped => event_types::AGENT_STOPPED,
        AgentState::Failed => event_types::AGENT_FAILED,
        AgentState::Crashed => event_types::AGENT_CRASHED,
    }
}

#[cfg(test)]
mod tests {
    use std::sync::Arc;
    use std::sync::atomic::{AtomicUsize, Ordering};

    use super::*;

    #[test]
    fn dropping_a_subscription_runs_the_cancel_action_exactly_once() {
        let cancelled = Arc::new(AtomicUsize::new(0));
        let counter = Arc::clone(&cancelled);
        let subscription = Subscription::new(move || {
            counter.fetch_add(1, Ordering::SeqCst);
        });
        assert_eq!(cancelled.load(Ordering::SeqCst), 0);

        drop(subscription);

        assert_eq!(cancelled.load(Ordering::SeqCst), 1);
    }

    /// A subscriber may own the subscription of another consumer, and a
    /// subscriber must be `Send + Sync`.
    #[test]
    fn a_subscription_can_be_shared_and_sent_between_threads() {
        fn assert_send_sync<T: Send + Sync>() {}
        assert_send_sync::<Subscription>();
    }

    #[test]
    fn each_state_has_its_own_event_type() {
        let types: Vec<_> = [
            AgentState::Starting,
            AgentState::Ready,
            AgentState::Busy,
            AgentState::Paused,
            AgentState::Stopping,
            AgentState::Stopped,
            AgentState::Failed,
            AgentState::Crashed,
        ]
        .map(agent_state_event_type)
        .to_vec();

        assert_eq!(
            types,
            [
                "agent.starting",
                "agent.ready",
                "agent.busy",
                "agent.paused",
                "agent.stopping",
                "agent.stopped",
                "agent.failed",
                "agent.crashed"
            ]
        );
        assert_eq!(agent_state_event_type(AgentState::Created), "agent.created");
    }
}
