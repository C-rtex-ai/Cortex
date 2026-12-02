//! Conversations between two Agents (WIT-58): every message of the bus one of
//! them sent the other, oldest first, read by the person without opening the
//! logs. The bus keeps them (ADR 0025): pending ones always, finished ones up
//! to its retention. Reading changes nothing.

use std::collections::HashMap;

use cortex_domain::error::CortexError;
use cortex_domain::ids::AgentId;
use cortex_domain::message::{Message, Sender};
use cortex_domain::permission::Action;
use cortex_domain::time::Timestamp;

use crate::{CallContext, CortexApi};

/// Two Agents that wrote to each other, and how much.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentPair {
    /// The two, in a stable order (by id).
    pub agents: (AgentId, AgentId),
    pub messages: usize,
    pub last_at: Timestamp,
}

/// The sender and the reader of `message` when one Agent wrote to another.
fn between(message: &Message) -> Option<(&AgentId, &AgentId)> {
    match message.sender() {
        Sender::Agent { agent_id, .. } if agent_id != message.reader() => {
            Some((agent_id, message.reader()))
        }
        _ => None,
    }
}

fn ordered(a: &AgentId, b: &AgentId) -> (AgentId, AgentId) {
    if a.as_str() <= b.as_str() {
        (a.clone(), b.clone())
    } else {
        (b.clone(), a.clone())
    }
}

impl CortexApi {
    /// Every pair of Agents that wrote to each other, the latest first.
    pub fn list_agent_conversations(&self) -> Result<Vec<AgentPair>, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::ReadMessages,
            |correlation_id| {
                let log = self.messages.load(correlation_id)?;
                // A removed Agent's conversations are not listed: the person
                // cannot reach that Agent any more.
                let agents: Vec<AgentId> = self
                    .agents
                    .list(correlation_id)?
                    .iter()
                    .map(|agent| agent.agent_id().clone())
                    .collect();
                let mut pairs: HashMap<(AgentId, AgentId), AgentPair> = HashMap::new();
                for message in log.messages() {
                    let Some((from, to)) = between(message) else {
                        continue;
                    };
                    if !agents.contains(from) || !agents.contains(to) {
                        continue;
                    }
                    let key = ordered(from, to);
                    let pair = pairs.entry(key.clone()).or_insert_with(|| AgentPair {
                        agents: key,
                        messages: 0,
                        last_at: message.sent_at(),
                    });
                    pair.messages += 1;
                    pair.last_at = pair.last_at.max(message.sent_at());
                }
                let mut pairs: Vec<AgentPair> = pairs.into_values().collect();
                pairs.sort_by(|a, b| {
                    b.last_at.cmp(&a.last_at).then_with(|| {
                        (a.agents.0.as_str(), a.agents.1.as_str())
                            .cmp(&(b.agents.0.as_str(), b.agents.1.as_str()))
                    })
                });
                Ok(pairs)
            },
        )
    }

    /// What `a` and `b` wrote to each other, oldest first: both directions,
    /// whatever channel, Task or state.
    pub fn read_agent_conversation(
        &self,
        a: &AgentId,
        b: &AgentId,
    ) -> Result<Vec<Message>, CortexError> {
        self.run_use_case_as(
            &CallContext::DESKTOP,
            Action::ReadMessages,
            |correlation_id| {
                let log = self.messages.load(correlation_id)?;
                let mut messages: Vec<Message> = log
                    .messages()
                    .iter()
                    .filter(|message| {
                        between(message).is_some_and(|(from, to)| {
                            (from == a && to == b) || (from == b && to == a)
                        })
                    })
                    .cloned()
                    .collect();
                messages.sort_by_key(Message::sequence);
                Ok(messages)
            },
        )
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::message::{MessageKind, Recipient, Topic};

    use crate::fixture::{Fixture, RUNTIME};
    use crate::{PostMessageRequest, ReadMessagesRequest};

    #[test]
    fn two_agents_read_as_one_conversation_in_order_and_other_messages_stay_out() {
        let fixture = Fixture::orchestrating(true);
        let alpha = fixture.agent_on(RUNTIME);
        let beta = fixture.agent_on(RUNTIME);
        let gamma = fixture.agent_on(RUNTIME);
        let as_alpha = fixture.caller_of(&alpha);
        let as_beta = fixture.caller_of(&beta);
        let as_gamma = fixture.caller_of(&gamma);
        let project_id = fixture.project().project_id().clone();
        let post = |context, to: &crate::Agent, body: &str| {
            fixture
                .api
                .post_message_as(
                    context,
                    PostMessageRequest {
                        project_id: project_id.clone(),
                        objective_id: None,
                        recipient: Recipient::Agent {
                            agent_id: to.agent_id().clone(),
                        },
                        kind: MessageKind::Status,
                        topic: Topic::Chat,
                        task_id: None,
                        action: None,
                        body: body.to_owned(),
                        reply_to: None,
                        dedupe_key: None,
                        ttl_seconds: None,
                    },
                )
                .unwrap();
        };
        post(&as_alpha, &beta, "one");
        post(&as_gamma, &alpha, "not ours");
        post(&as_beta, &alpha, "two");
        post(&as_alpha, &beta, "three");

        let conversation = fixture
            .api
            .read_agent_conversation(beta.agent_id(), alpha.agent_id())
            .unwrap();
        let bodies: Vec<&str> = conversation.iter().map(|message| message.body()).collect();
        assert_eq!(bodies, ["one", "two", "three"]);
        assert_eq!(conversation[1].reader(), alpha.agent_id());

        let pairs = fixture.api.list_agent_conversations().unwrap();
        assert_eq!(pairs.len(), 2);
        let ours = pairs
            .iter()
            .find(|pair| [&pair.agents.0, &pair.agents.1].contains(&beta.agent_id()))
            .unwrap();
        assert_eq!(ours.messages, 3);
        // Reading changes nothing: the messages still wait for their readers.
        let inbox = fixture
            .api
            .read_messages_as(
                &crate::CallContext::DESKTOP,
                ReadMessagesRequest {
                    project_id: None,
                    objective_id: None,
                    after: None,
                },
            )
            .unwrap();
        assert_eq!(inbox.messages.len(), 4);

        // A removed agent's conversations are no longer listed, even after a
        // restart of the window (the list is read from the Core each time).
        fixture.api.stop_agent(gamma.agent_id()).unwrap();
        fixture.api.remove_agent(gamma.agent_id()).unwrap();
        let pairs = fixture.api.list_agent_conversations().unwrap();
        assert_eq!(pairs.len(), 1);
        assert!(
            !pairs
                .iter()
                .any(|pair| [&pair.agents.0, &pair.agents.1].contains(&gamma.agent_id()))
        );
    }
}
