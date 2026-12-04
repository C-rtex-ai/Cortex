//! The Console feed (WIT-30) as the Application keeps it: the entries that
//! are not a runtime's own report (who sent an input, delegations) and the one
//! way every entry gets into the Agent's output and its transcript. The
//! entries themselves are `cortex_domain::feed`.

use std::sync::Arc;

use cortex_domain::agent_manager::AgentManager;
use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::feed::{FeedEntry, FeedPeer, FeedSender};
use cortex_domain::ids::{AgentId, CorrelationId, SessionId};
use cortex_domain::ports::TranscriptStore;
use cortex_domain::process::OutputStream;
use cortex_domain::redaction::Redactor;
use cortex_domain::session::SessionRegistry;
use cortex_domain::voice::VoiceClip;

use crate::CortexApi;
use crate::context::{CallContext, Caller};

/// Keeps `entry` for the Agent: redacted first (it can carry commands and tool
/// output), in its output, and then in its transcript. Fenced by `session_id`
/// like a line of output; `None` for a fact no session produced. It never
/// fails: a feed that cannot be kept must not hold up what it describes.
pub(crate) fn keep(
    sessions: &SessionRegistry,
    transcripts: &dyn TranscriptStore,
    redactor: &Redactor,
    agent_id: &AgentId,
    session_id: Option<&SessionId>,
    entry: FeedEntry,
) {
    let entry = entry.redacted(redactor);
    let line = match session_id {
        Some(session_id) => sessions.record_feed(agent_id, session_id, &entry),
        None => sessions.record_agent_feed(agent_id, &entry),
    };
    if let Some(line) = line {
        transcripts.append(agent_id, OutputStream::Event, &line);
    }
}

impl CortexApi {
    /// Who an input made through `context` is from, as the feed shows it.
    pub(crate) fn feed_sender(
        &self,
        context: &CallContext,
        correlation_id: &CorrelationId,
    ) -> FeedSender {
        match context.caller() {
            // A remote client acts as the user.
            Caller::User | Caller::Client { .. } => FeedSender::User,
            Caller::Agent { agent_id, .. } => FeedSender::Agent {
                agent_id: agent_id.as_str().to_owned(),
                name: self.agents.get(agent_id, correlation_id).map_or_else(
                    |_| agent_id.as_str().to_owned(),
                    |agent| agent.display_name().to_string(),
                ),
            },
            Caller::Hook { origin } => FeedSender::Hook {
                name: origin.hooks().last().cloned().unwrap_or_default(),
            },
        }
    }

    /// The input `from` delivered to the Agent's session, for the feed.
    pub(crate) fn feed_input(
        &self,
        agent_id: &AgentId,
        session_id: &SessionId,
        from: FeedSender,
        text: &str,
        voice: Option<VoiceClip>,
    ) {
        keep(
            &self.sessions,
            self.transcripts.as_ref(),
            &self.redactor(),
            agent_id,
            Some(session_id),
            FeedEntry::Message {
                from,
                text: text.to_owned(),
                voice,
            },
        );
    }
}

/// Copies `delegation.created` and `delegation.finished` into the feed of both
/// Agents, with only what the event carries: the other Agent (named when it
/// still exists), the Task of a creation and the state of an end.
pub(crate) struct DelegationFeed {
    pub(crate) agents: Arc<AgentManager>,
    pub(crate) sessions: Arc<SessionRegistry>,
    pub(crate) transcripts: Arc<dyn TranscriptStore>,
}

impl EventSubscriber for DelegationFeed {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        let (phase, outcome) = match event.event_type {
            event_types::DELEGATION_CREATED => ("created", None),
            event_types::DELEGATION_FINISHED => ("finished", event.payload["state"].as_str()),
            _ => return Ok(()),
        };
        let (Some(from), Some(to)) = (event.payload["from"].as_str(), event.payload["to"].as_str())
        else {
            return Err(CortexError::new(
                "event.malformed_payload",
                ErrorCategory::Internal,
                format!(
                    "Event {} names no delegating and delegated Agent for the console feed",
                    event.event_type
                ),
                &event.correlation_id,
            ));
        };
        let redactor = Redactor::default();
        for (agent, peer, direction) in [(from, to, "out"), (to, from, "in")] {
            let peer_id = AgentId::from_string(peer);
            let name = self
                .agents
                .get(&peer_id, &event.correlation_id)
                .ok()
                .map(|peer| peer.display_name().to_string());
            keep(
                &self.sessions,
                self.transcripts.as_ref(),
                &redactor,
                &AgentId::from_string(agent),
                None,
                FeedEntry::Delegation {
                    phase,
                    direction,
                    peer: FeedPeer {
                        agent_id: peer.to_owned(),
                        name,
                    },
                    task_id: event.payload["task_id"].as_str().map(str::to_owned),
                    title: None,
                    outcome: outcome.map(str::to_owned),
                },
            );
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use std::collections::BTreeMap;

    use cortex_domain::ids::EventId;
    use cortex_domain::ports::EventBusPort;
    use cortex_domain::testing::SequentialIds;
    use cortex_domain::time::Timestamp;
    use serde_json::{Value, json};

    use super::*;
    use crate::fixture::{Fixture, RUNTIME};
    use crate::{CreateAgentRequest, InteractionMode};

    fn started_agent(fixture: &Fixture, name: &str) -> AgentId {
        let agent = fixture
            .api
            .create_agent(CreateAgentRequest {
                display_name: name.to_owned(),
                project_id: fixture.project().project_id().clone(),
                runtime_id: RUNTIME.to_owned(),
                config: BTreeMap::new(),
                interaction: InteractionMode::Structured,
                role: Default::default(),
            })
            .unwrap();
        fixture.api.start_agent(agent.agent_id()).unwrap();
        agent.agent_id().clone()
    }

    fn publish(fixture: &Fixture, event_type: &'static str, payload: Value) {
        let ids = SequentialIds::new("event");
        fixture.bus.publish(Event {
            event_id: EventId::generate(&ids),
            event_type,
            timestamp: Timestamp::from_unix_millis(5_000),
            source: "CollaborationEngine",
            correlation_id: CorrelationId::generate(&ids),
            payload,
        });
    }

    fn entries(fixture: &Fixture, agent: &AgentId) -> Vec<Value> {
        fixture
            .api
            .agent_output(agent, None)
            .unwrap()
            .lines
            .iter()
            .filter(|line| line.stream == OutputStream::Event)
            .map(|line| serde_json::from_str(&line.text).unwrap())
            .collect()
    }

    #[test]
    fn a_delegation_is_an_entry_of_both_agents_with_only_what_the_event_carries() {
        let fixture = Fixture::new();
        let planner = started_agent(&fixture, "Planner");
        let coder = started_agent(&fixture, "Coder");
        let ids = json!({"delegation_id": "d1", "project_id": "p1",
                         "from": planner.as_str(), "to": coder.as_str()});
        let mut created = ids.clone();
        created["objective_id"] = json!("o1");
        created["task_id"] = json!("t1");
        let mut finished = ids;
        finished["state"] = json!("completed");

        publish(&fixture, event_types::DELEGATION_CREATED, created);
        publish(&fixture, event_types::DELEGATION_FINISHED, finished);

        let (out, inbound) = (entries(&fixture, &planner), entries(&fixture, &coder));
        assert_eq!(
            out[0],
            json!({"kind": "delegation", "at": "1970-01-01T00:00:01.000Z",
                   "phase": "created", "direction": "out", "task_id": "t1",
                   "peer": {"agent_id": coder.as_str(), "name": "Coder"}})
        );
        assert_eq!(
            inbound[0]["peer"],
            json!({"agent_id": planner.as_str(), "name": "Planner"})
        );
        assert_eq!(inbound[0]["direction"], "in");
        assert_eq!(out[1]["phase"], "finished");
        assert_eq!(out[1]["outcome"], "completed");
        assert!(out[1].get("task_id").is_none(), "the end event has none");
        assert!(out[0].get("title").is_none(), "nothing carries a title");
        assert_eq!(inbound[1]["direction"], "in");
        assert_eq!(fixture.transcripts.kept(&planner).unwrap().len(), 2);
    }

    #[test]
    fn a_delegation_of_an_agent_that_is_gone_or_a_malformed_one_records_nothing() {
        let fixture = Fixture::new();
        let coder = started_agent(&fixture, "Coder");

        publish(
            &fixture,
            event_types::DELEGATION_CREATED,
            json!({"from": "ghost", "to": coder.as_str(), "task_id": "t1"}),
        );
        publish(
            &fixture,
            event_types::DELEGATION_CREATED,
            json!({"to": "x"}),
        );

        let seen = entries(&fixture, &coder);
        assert_eq!(seen.len(), 1, "only the Agent that exists");
        assert_eq!(seen[0]["peer"], json!({"agent_id": "ghost"}));
    }
}
