//! The use cases of the Message Bus (S09, ADR 0025): post, read and ack a
//! message between Agents of a Project or of an Objective. The Core decides
//! who belongs to a channel, from its own records: an Agent of the project,
//! or one that runs or ran an Execution of the Objective. The domain's
//! [`MessageLog`] decides every change of a message; this layer resolves the
//! channel, checks permissions, persists under the bus's own lock and
//! publishes the `message.*` facts after releasing it. It never takes the
//! Orchestrator's lock nor calls a runtime: a full or failing bus cannot hold
//! a dispatch up.

use std::sync::{Arc, PoisonError};

use cortex_domain::agent::{Agent, AgentRole};
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::event_types;
use cortex_domain::execution::ExecutionState;
use cortex_domain::ids::{AgentId, CorrelationId, MessageId, ObjectiveId, ProjectId, TaskId};
use cortex_domain::message::{
    Acked, Channel, Draft, Inbox, MAX_TTL_SECONDS, Message, MessageKind, MessageLog, Posted,
    Reader, Recipient, Sender, Topic, inbox_notice,
};
use cortex_domain::permission::{Action, CallerKind, Decision};
use cortex_domain::ports::{ClockPort, LogLevel, LogPort, LogRecord, MessageRepository};
use cortex_domain::task::{Objective, Task};
use serde_json::{Value, json};

use crate::agent::project_not_found;
use crate::{CallContext, Caller, CortexApi, permission_denied};

/// Source of the `message.*` events.
const MESSAGE_SOURCE: &str = "MessageBus";
const MODULE: &str = "application.messages";

/// Tells an Agent, in each turn Cortex starts for it (a Task, or the user's
/// input), how many messages wait in its inbox. Only the count: no body of
/// another agent reaches the turn. Off without MCP, where the Agent has no
/// tool to read them.
pub(crate) struct InboxNotifier {
    messages: Option<Arc<dyn MessageRepository>>,
    clock: Arc<dyn ClockPort>,
    log: Arc<dyn LogPort>,
}

impl InboxNotifier {
    pub(crate) fn new(
        messages: Option<Arc<dyn MessageRepository>>,
        clock: Arc<dyn ClockPort>,
        log: Arc<dyn LogPort>,
    ) -> Self {
        Self {
            messages,
            clock,
            log,
        }
    }

    /// `input` with the notice after it, or unchanged when nothing waits. A
    /// log that cannot be read is logged and leaves the turn as it was: the
    /// bus never holds a turn up.
    pub(crate) fn notify(
        &self,
        agent_id: &AgentId,
        input: &str,
        correlation_id: &CorrelationId,
    ) -> String {
        let Some(messages) = &self.messages else {
            return input.to_owned();
        };
        let waiting = match messages.load(correlation_id) {
            Ok(log) => log.waiting_for(agent_id, self.clock.now()),
            Err(error) => {
                self.log.log(
                    LogRecord::new(
                        LogLevel::Warn,
                        MODULE,
                        "messages.notice_skipped",
                        correlation_id,
                    )
                    .field("agent_id", agent_id.as_str())
                    .field("code", error.code()),
                );
                0
            }
        };
        match inbox_notice(waiting) {
            Some(notice) => format!(
                "{input}

{notice}"
            ),
            None => input.to_owned(),
        }
    }
}

/// A message as a surface asks the bus to deliver it.
#[derive(Debug, Clone)]
pub struct PostMessageRequest {
    pub project_id: ProjectId,
    /// Narrows the channel to the Objective's participants.
    pub objective_id: Option<ObjectiveId>,
    pub recipient: Recipient,
    pub kind: MessageKind,
    /// What it is about: conversation, a finding, a decision, a blocker, a
    /// call for help or a clarification, or a result (WIT-55).
    pub topic: Topic,
    /// The Task it is about: one of the channel's (its project's, or its
    /// Objective's). Naming it changes nothing on the Task.
    pub task_id: Option<TaskId>,
    /// The Core action a request asks the reader for, by name
    /// (`cancel_task`...). Allowed only if both sides may take it.
    pub action: Option<String>,
    /// Untrusted text; redacted before it is stored.
    pub body: String,
    pub reply_to: Option<MessageId>,
    pub dedupe_key: Option<String>,
    pub ttl_seconds: Option<u32>,
}

/// Which waiting messages a read returns: the caller's, in a channel when
/// one is named, after a sequence.
#[derive(Debug, Clone, Default)]
pub struct ReadMessagesRequest {
    pub project_id: Option<ProjectId>,
    pub objective_id: Option<ObjectiveId>,
    pub after: Option<u64>,
}

impl CortexApi {
    /// Posts a message for its reader (ADR 0025). The sender is the caller,
    /// never the message: an Agent may only write in a channel it belongs to,
    /// to an Agent of that channel or to a running Execution in it. A repeat
    /// of the sender's dedupe key returns the first message. Every refusal
    /// after authorization is published as `message.rejected`.
    pub fn post_message_as(
        &self,
        context: &CallContext,
        request: PostMessageRequest,
    ) -> Result<Posted, CortexError> {
        self.run_use_case_as(context, Action::PostMessage, |correlation_id| {
            let refused = json!({
                "sender": sender_value(context.caller()),
                "project_id": request.project_id.as_str(),
                "objective_id": request.objective_id.as_ref().map(ObjectiveId::as_str),
                "recipient": serde_json::to_value(&request.recipient).unwrap_or(Value::Null),
                "kind": request.kind.as_str(),
                "topic": request.topic.as_str(),
                "task_id": request.task_id.as_ref().map(TaskId::as_str),
            });
            self.post_message(context, request, correlation_id)
                .inspect_err(|error| {
                    let mut payload = refused;
                    payload["reason"] = error.code().into();
                    self.publish(
                        event_types::MESSAGE_REJECTED,
                        MESSAGE_SOURCE,
                        correlation_id,
                        payload,
                    );
                })
        })
    }

    /// The messages waiting for the caller: an Agent reads its own, in sequence
    /// order, and may narrow them only to a channel it belongs to; the user
    /// reads every inbox. Reading changes nothing.
    pub fn read_messages_as(
        &self,
        context: &CallContext,
        request: ReadMessagesRequest,
    ) -> Result<Inbox, CortexError> {
        self.run_use_case_as(context, Action::ReadMessages, |correlation_id| {
            let reader = reader_of(context, Action::ReadMessages, correlation_id)?;
            let channel = self.message_channel(
                request.project_id.as_ref(),
                request.objective_id.as_ref(),
                correlation_id,
            )?;
            if let (Reader::Agent(agent_id), Some((channel, objective))) = (&reader, &channel) {
                let agent = self.agents.get(agent_id, correlation_id)?;
                if !belongs(&agent, channel, objective.as_ref()) {
                    return Err(out_of_scope(agent_id, channel, correlation_id));
                }
            }
            let log = self.messages.load(correlation_id)?;
            Ok(log.inbox(
                &reader,
                channel.as_ref().map(|(channel, _)| channel),
                request.after,
                self.clock.now(),
            ))
        })
    }

    /// Acks a message the caller reads; acking it again returns it unchanged.
    /// Only its reader (or the user) may: another Agent's message is
    /// `message.not_found`.
    pub fn ack_message_as(
        &self,
        context: &CallContext,
        message_id: &MessageId,
    ) -> Result<Message, CortexError> {
        self.run_use_case_as(context, Action::AckMessage, |correlation_id| {
            let reader = reader_of(context, Action::AckMessage, correlation_id)?;
            let now = self.clock.now();
            let (acked, expired) = self.change_messages(correlation_id, |log| {
                let acked = log.ack(message_id, &reader, now, correlation_id);
                let changed = matches!(acked, Ok(Acked::Now(_)));
                (acked, changed)
            })?;
            self.publish_expired(&expired);
            match acked? {
                Acked::Now(message) => {
                    self.publish(
                        event_types::MESSAGE_ACKED,
                        MESSAGE_SOURCE,
                        message.correlation_id(),
                        json!({
                            "message_id": message.message_id().as_str(),
                            "reader_agent_id": message.reader().as_str(),
                            "by": sender_value(context.caller()),
                        }),
                    );
                    Ok(message)
                }
                Acked::Already(message) => Ok(message),
            }
        })
    }

    fn post_message(
        &self,
        context: &CallContext,
        request: PostMessageRequest,
        correlation_id: &CorrelationId,
    ) -> Result<Posted, CortexError> {
        let sender = match context.caller() {
            Caller::User | Caller::Client { .. } => Sender::User,
            Caller::Agent {
                agent_id,
                session_id,
            } => Sender::Agent {
                agent_id: agent_id.clone(),
                session_id: session_id.clone(),
            },
            Caller::Hook { .. } => {
                return Err(permission_denied(
                    context,
                    Action::PostMessage,
                    correlation_id,
                ));
            }
        };
        let (channel, objective) = self.channel_in(
            &request.project_id,
            request.objective_id.as_ref(),
            correlation_id,
        )?;
        if let Sender::Agent { agent_id, .. } = &sender {
            let agent = self.agents.get(agent_id, correlation_id)?;
            if !belongs(&agent, &channel, objective.as_ref()) {
                return Err(out_of_scope(agent_id, &channel, correlation_id));
            }
        }
        let reader = self.message_reader(
            &request.recipient,
            &channel,
            objective.as_ref(),
            correlation_id,
        )?;
        if let Some(task_id) = &request.task_id {
            self.check_task_in(task_id, &channel, correlation_id)?;
        }
        let action = request
            .action
            .as_deref()
            .map(|name| self.requested_action(context, name, &reader, correlation_id))
            .transpose()?;
        let draft = Draft {
            message_id: MessageId::generate(self.ids.as_ref()),
            channel,
            sender,
            recipient: request.recipient,
            reader,
            kind: request.kind,
            topic: request.topic,
            task_id: request.task_id,
            action,
            body: request.body,
            reply_to: request.reply_to,
            dedupe_key: request.dedupe_key,
            ttl_seconds: request.ttl_seconds,
        };
        let redactor = self.redactor();
        let now = self.clock.now();
        let (posted, expired) = self.change_messages(correlation_id, |log| {
            let posted = log.post(draft, &redactor, now, correlation_id);
            let changed = matches!(posted, Ok(Posted::Sent(_)));
            (posted, changed)
        })?;
        self.publish_expired(&expired);
        let posted = posted?;
        if let Posted::Sent(message) = &posted {
            self.publish_sent(message, sender_value(context.caller()));
            self.mirror_direct_message(message, correlation_id);
        }
        Ok(posted)
    }

    /// Posts a notice from Cortex itself to `reader`: the outcome of a
    /// delegation (WIT-22, ADR 0037), which Cortex holds as a fact and its
    /// reader weighs as data. Not a use case: no caller to authorize. A repeat
    /// of `dedupe_key` returns the first notice, so a notice that was posted
    /// and not recorded is never posted twice.
    pub(crate) fn post_core_message(
        &self,
        project_id: &ProjectId,
        reader: &AgentId,
        kind: MessageKind,
        body: String,
        dedupe_key: Option<String>,
        correlation_id: &CorrelationId,
    ) -> Result<Posted, CortexError> {
        let draft = Draft {
            message_id: MessageId::generate(self.ids.as_ref()),
            channel: Channel::Project {
                project_id: project_id.clone(),
            },
            sender: Sender::Core,
            recipient: Recipient::Agent {
                agent_id: reader.clone(),
            },
            reader: reader.clone(),
            kind,
            topic: Topic::Chat,
            task_id: None,
            action: None,
            body,
            reply_to: None,
            dedupe_key,
            ttl_seconds: Some(MAX_TTL_SECONDS),
        };
        let redactor = self.redactor();
        let now = self.clock.now();
        let (posted, expired) = self.change_messages(correlation_id, |log| {
            let posted = log.post(draft, &redactor, now, correlation_id);
            let changed = matches!(posted, Ok(Posted::Sent(_)));
            (posted, changed)
        })?;
        self.publish_expired(&expired);
        let posted = posted?;
        if let Posted::Sent(message) = &posted {
            self.publish_sent(message, json!({"kind": "core"}));
        }
        Ok(posted)
    }

    /// The fact that the bus stored `message`, from `sender`.
    fn publish_sent(&self, message: &Message, sender: Value) {
        self.publish(
            event_types::MESSAGE_SENT,
            MESSAGE_SOURCE,
            message.correlation_id(),
            json!({
                "message_id": message.message_id().as_str(),
                "sequence": message.sequence(),
                "channel": serde_json::to_value(message.channel()).unwrap_or(Value::Null),
                "sender": sender,
                "recipient": serde_json::to_value(message.recipient()).unwrap_or(Value::Null),
                "reader_agent_id": message.reader().as_str(),
                "kind": message.kind().as_str(),
                "topic": message.topic().as_str(),
                "task_id": message.task_id().map(TaskId::as_str),
                "action": message.action(),
                "expires_at": message.expires_at().to_rfc3339(),
            }),
        );
    }

    /// Runs `change` on the stored log under the bus's lock, after recording
    /// the expiries due now, and writes the log back when either changed it
    /// (`change` says whether it did). Returns its result and the messages
    /// that expired, to be published once the lock is released.
    fn change_messages<T>(
        &self,
        correlation_id: &CorrelationId,
        change: impl FnOnce(&mut MessageLog) -> (T, bool),
    ) -> Result<(T, Vec<Message>), CortexError> {
        let _writer = self
            .message_writer
            .lock()
            .unwrap_or_else(PoisonError::into_inner);
        let mut log = self.messages.load(correlation_id)?;
        let expired = log.expire(self.clock.now());
        let (result, changed) = change(&mut log);
        if changed || !expired.is_empty() {
            log.prune();
            self.messages.save(&log, correlation_id)?;
        }
        Ok((result, expired))
    }

    fn publish_expired(&self, expired: &[Message]) {
        for message in expired {
            self.publish(
                event_types::MESSAGE_EXPIRED,
                MESSAGE_SOURCE,
                message.correlation_id(),
                json!({
                    "message_id": message.message_id().as_str(),
                    "reader_agent_id": message.reader().as_str(),
                    "sender": serde_json::to_value(message.sender()).unwrap_or(Value::Null),
                    "expires_at": message.expires_at().to_rfc3339(),
                }),
            );
        }
    }

    /// The channel `project_id` and `objective_id` name, with the Objective;
    /// `None` when they name none. An Objective alone names its project.
    fn message_channel(
        &self,
        project_id: Option<&ProjectId>,
        objective_id: Option<&ObjectiveId>,
        correlation_id: &CorrelationId,
    ) -> Result<Option<(Channel, Option<Objective>)>, CortexError> {
        let project_id = match (project_id, objective_id) {
            (Some(project_id), _) => project_id.clone(),
            (None, Some(objective_id)) => self
                .orchestrator
                .get(objective_id, correlation_id)?
                .project_id()
                .clone(),
            (None, None) => return Ok(None),
        };
        self.channel_in(&project_id, objective_id, correlation_id)
            .map(Some)
    }

    /// The channel of `project_id`, or of its Objective `objective_id`, with
    /// that Objective.
    fn channel_in(
        &self,
        project_id: &ProjectId,
        objective_id: Option<&ObjectiveId>,
        correlation_id: &CorrelationId,
    ) -> Result<(Channel, Option<Objective>), CortexError> {
        if self.projects.get(project_id, correlation_id)?.is_none() {
            return Err(project_not_found(project_id, correlation_id));
        }
        let Some(objective_id) = objective_id else {
            let channel = Channel::Project {
                project_id: project_id.clone(),
            };
            return Ok((channel, None));
        };
        let objective = self.orchestrator.get(objective_id, correlation_id)?;
        if objective.project_id() != project_id {
            return Err(CortexError::new(
                "message.out_of_scope",
                ErrorCategory::User,
                format!("Objective {objective_id} is not in project {project_id}"),
                correlation_id,
            ));
        }
        let channel = Channel::Objective {
            project_id: project_id.clone(),
            objective_id: objective_id.clone(),
        };
        Ok((channel, Some(objective)))
    }

    /// The Agent that reads a message for `recipient` in `channel`: the
    /// recipient Agent, or the one running the Execution. Either must belong
    /// to the channel; an Execution must be running.
    fn message_reader(
        &self,
        recipient: &Recipient,
        channel: &Channel,
        objective: Option<&Objective>,
        correlation_id: &CorrelationId,
    ) -> Result<AgentId, CortexError> {
        let agent_id = match recipient {
            Recipient::Agent { agent_id } => agent_id.clone(),
            // The coordinator belongs to the project, not to an Objective it
            // never runs an Execution of.
            Recipient::Coordinator => return self.coordinator_of(channel, correlation_id),
            Recipient::Execution { execution_id } => {
                let objectives = match objective {
                    Some(objective) => vec![objective.clone()],
                    None => self.orchestrator.list(correlation_id)?,
                };
                let execution = objectives
                    .iter()
                    .filter(|objective| objective.project_id() == channel.project_id())
                    .flat_map(Objective::executions)
                    .find(|execution| execution.execution_id() == execution_id)
                    .ok_or_else(|| {
                        CortexError::new(
                            "execution.not_found",
                            ErrorCategory::User,
                            format!("Execution {execution_id} is not in this channel"),
                            correlation_id,
                        )
                        .with_remediation("Read the task (get_task_status) for its attempts.")
                    })?;
                if execution.state() != ExecutionState::Running {
                    return Err(CortexError::new(
                        "message.recipient_unavailable",
                        ErrorCategory::User,
                        format!(
                            "Execution {execution_id} is {} and reads no more messages",
                            execution.state().as_str()
                        ),
                        correlation_id,
                    )
                    .with_remediation("Address its Agent instead."));
                }
                execution.agent_id().clone()
            }
        };
        let agent = self.agents.get(&agent_id, correlation_id)?;
        if !belongs(&agent, channel, objective) {
            return Err(out_of_scope(&agent_id, channel, correlation_id));
        }
        Ok(agent_id)
    }

    /// The project's coordinator: its one Agent with the Orchestrator role.
    /// None is `message.no_coordinator`; several, `message.coordinator_ambiguous`
    /// (the sender then names the one it means).
    fn coordinator_of(
        &self,
        channel: &Channel,
        correlation_id: &CorrelationId,
    ) -> Result<AgentId, CortexError> {
        let agents = self.agents.list(correlation_id)?;
        let mut coordinators = agents.iter().filter(|agent| {
            agent.project_id() == channel.project_id() && agent.role() == AgentRole::Orchestrator
        });
        match (coordinators.next(), coordinators.next()) {
            (Some(coordinator), None) => Ok(coordinator.agent_id().clone()),
            (None, _) => Err(CortexError::new(
                "message.no_coordinator",
                ErrorCategory::User,
                format!(
                    "Project {} has no Agent with the Orchestrator role",
                    channel.project_id()
                ),
                correlation_id,
            )
            .with_remediation(
                "Address an Agent by its id, or post in the group for the person to see.",
            )),
            (Some(_), Some(_)) => Err(CortexError::new(
                "message.coordinator_ambiguous",
                ErrorCategory::User,
                format!(
                    "Project {} has more than one Agent with the Orchestrator role",
                    channel.project_id()
                ),
                correlation_id,
            )
            .with_remediation("Address the coordinator you mean by its Agent id.")),
        }
    }

    /// Refuses a `task_id` that is not a Task of `channel`: of its project,
    /// and of its Objective when it names one. A Task of another project is
    /// `task.not_found`, not told apart from one that does not exist.
    fn check_task_in(
        &self,
        task_id: &TaskId,
        channel: &Channel,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let objective = self.orchestrator.objective_of(task_id, correlation_id)?;
        let inside = objective.project_id() == channel.project_id()
            && channel
                .objective_id()
                .is_none_or(|objective_id| objective.objective_id() == objective_id);
        if inside {
            Ok(())
        } else {
            Err(Task::not_found_error(task_id, correlation_id))
        }
    }

    /// The action a request names, allowed to the sender and to the reader
    /// (an Agent): a message never asks for what either side may not do, so
    /// the channel cannot lend a permission.
    fn requested_action(
        &self,
        context: &CallContext,
        name: &str,
        reader: &AgentId,
        correlation_id: &CorrelationId,
    ) -> Result<Action, CortexError> {
        let action = Action::from_name(name).ok_or_else(|| {
            CortexError::new(
                "message.invalid_action",
                ErrorCategory::User,
                format!("\"{name}\" is not an action of Cortex"),
                correlation_id,
            )
            .with_remediation("Name a Cortex tool (get_task_status...), or none.")
        })?;
        if self.permissions.check(context.kind(), action) == Decision::Deny {
            return Err(permission_denied(context, action, correlation_id));
        }
        // The reader is judged as what it is: a Worker or an Orchestrator.
        let reader_kind = CallerKind::for_agent(self.agents.get(reader, correlation_id)?.role());
        if self.permissions.check(reader_kind, action) == Decision::Deny {
            return Err(CortexError::new(
                "permission.denied",
                ErrorCategory::User,
                format!(
                    "Agent {reader} may not {} (a {} action), so no message may ask it to",
                    action.as_str(),
                    action.class().as_str()
                ),
                correlation_id,
            )
            .with_remediation("Only the user may do this: ask them to do it in Cortex."));
        }
        Ok(action)
    }
}

/// Who reads or acks: an Agent its own messages, the user (or one of its
/// clients) every inbox. A hook has no inbox.
fn reader_of(
    context: &CallContext,
    action: Action,
    correlation_id: &CorrelationId,
) -> Result<Reader, CortexError> {
    match context.caller() {
        Caller::User | Caller::Client { .. } => Ok(Reader::User),
        Caller::Agent { agent_id, .. } => Ok(Reader::Agent(agent_id.clone())),
        Caller::Hook { .. } => Err(permission_denied(context, action, correlation_id)),
    }
}

/// Whether `agent` belongs to `channel`: an Agent of its project and, for an
/// Objective, one that runs or ran an Execution of it.
fn belongs(agent: &Agent, channel: &Channel, objective: Option<&Objective>) -> bool {
    agent.project_id() == channel.project_id()
        && objective.is_none_or(|objective| {
            objective
                .executions()
                .iter()
                .any(|execution| execution.agent_id() == agent.agent_id())
        })
}

fn out_of_scope(
    agent_id: &AgentId,
    channel: &Channel,
    correlation_id: &CorrelationId,
) -> CortexError {
    let scope = match channel {
        Channel::Project { project_id } => format!("project {project_id}"),
        Channel::Objective { objective_id, .. } => format!("objective {objective_id}"),
    };
    CortexError::new(
        "message.out_of_scope",
        ErrorCategory::User,
        format!("Agent {agent_id} does not belong to {scope}"),
        correlation_id,
    )
    .with_remediation(
        "A project's channel is for its Agents; an objective's, for the Agents that work on it.",
    )
}

/// `{"kind": "user"}` (a client acts as the user), `{"kind": "agent",
/// "agent_id": ...}` or `{"kind": "hook"}`, for the `message.*` facts.
fn sender_value(caller: &Caller) -> Value {
    match caller {
        Caller::Agent { agent_id, .. } => json!({"kind": "agent", "agent_id": agent_id.as_str()}),
        Caller::User | Caller::Client { .. } => json!({"kind": "user"}),
        Caller::Hook { .. } => json!({"kind": "hook"}),
    }
}

#[cfg(test)]
mod tests;
