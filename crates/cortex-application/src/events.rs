//! The feed of Agent events a surface polls (TODO 6.6, ADR 0008): a bounded
//! copy of `agent.created`, `agent.state_changed`, `agent.removed` and the
//! turn ends of its sessions (`session.turn_completed`/`turn_failed`, ADR
//! 0009) as stable Application types, never the Event Bus or its payloads.
//! Publishing only appends under a short lock, so a client that never polls
//! slows nothing down: the oldest events are dropped, and counted.

use std::collections::VecDeque;
use std::sync::{Mutex, MutexGuard, PoisonError};

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::event::{Event, EventSubscriber, event_types};
use cortex_domain::ids::AgentId;
use cortex_domain::lifecycle::AgentState;
use cortex_domain::permission::Action;
use cortex_domain::time::Timestamp;
use serde_json::Value;

use crate::CortexApi;
use crate::context::CallContext;

/// Events kept for the pollers.
const CAPACITY: usize = 256;

/// One fact about an Agent, numbered in publication order from 0.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AgentEvent {
    pub seq: u64,
    pub agent_id: AgentId,
    pub timestamp: Timestamp,
    pub change: AgentChange,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AgentChange {
    Created,
    StateChanged {
        from: AgentState,
        to: AgentState,
        reason: String,
        /// The code of the failure of `FAILED` and `CRASHED`.
        failure_code: Option<String>,
    },
    Removed,
    /// A turn of the Agent's session ended with a result (cut to 4 096
    /// characters, `result_truncated` then).
    TurnCompleted {
        result: Option<String>,
        result_truncated: bool,
    },
    /// A turn failed; `cause` is `interrupted`, `runtime_error` or
    /// `process_exited`.
    TurnFailed {
        cause: String,
        message: String,
    },
}

/// The events after a cursor. `dropped` counts those the cursor missed
/// because they left the feed; `next_after` is the cursor of the next poll.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct AgentEventSlice {
    pub events: Vec<AgentEvent>,
    pub dropped: u64,
    pub next_after: Option<u64>,
}

#[derive(Default)]
pub(crate) struct AgentEventFeed(Mutex<FeedState>);

#[derive(Default)]
struct FeedState {
    events: VecDeque<AgentEvent>,
    /// The first `seq` of this run of Cortex.
    first_seq: u64,
    next_seq: u64,
}

impl AgentEventFeed {
    /// A feed whose numbers start at `start` in microseconds since the Unix
    /// epoch: a later run of Cortex numbers its events above every cursor an
    /// earlier run could have handed out (unless that run published more than
    /// a thousand events per millisecond it lasted).
    pub(crate) fn starting_at(start: Timestamp) -> Self {
        let first_seq = u64::try_from(start.as_unix_millis())
            .unwrap_or(0)
            .saturating_mul(1000);
        Self(Mutex::new(FeedState {
            events: VecDeque::new(),
            first_seq,
            next_seq: first_seq,
        }))
    }

    /// The events after `after` (all of them for `None`), like
    /// `OutputBuffer::since`. A cursor this run never issued comes from
    /// another run of Cortex and counts as `None`, so `dropped` counts only
    /// the events of this run the reader missed.
    pub(crate) fn since(&self, after: Option<u64>) -> AgentEventSlice {
        let state = self.lock();
        let after = after.filter(|seq| (state.first_seq..state.next_seq).contains(seq));
        let first_wanted = after.map_or(state.first_seq, |seq| seq + 1);
        let first_kept = state
            .events
            .front()
            .map_or(state.next_seq, |event| event.seq);
        let events: Vec<AgentEvent> = state
            .events
            .iter()
            .filter(|event| event.seq >= first_wanted)
            .cloned()
            .collect();
        AgentEventSlice {
            dropped: first_kept.saturating_sub(first_wanted),
            next_after: events.last().map(|event| event.seq).or(after),
            events,
        }
    }

    fn push(&self, agent_id: AgentId, timestamp: Timestamp, change: AgentChange) {
        let mut state = self.lock();
        let seq = state.next_seq;
        state.next_seq += 1;
        state.events.push_back(AgentEvent {
            seq,
            agent_id,
            timestamp,
            change,
        });
        if state.events.len() > CAPACITY {
            state.events.pop_front();
        }
    }

    fn lock(&self) -> MutexGuard<'_, FeedState> {
        self.0.lock().unwrap_or_else(PoisonError::into_inner)
    }
}

impl EventSubscriber for AgentEventFeed {
    fn on_event(&self, event: &Event) -> Result<(), CortexError> {
        let change = match event.event_type {
            event_types::AGENT_CREATED => AgentChange::Created,
            event_types::AGENT_REMOVED => AgentChange::Removed,
            event_types::AGENT_STATE_CHANGED => {
                state_change(&event.payload).ok_or_else(|| malformed(event))?
            }
            event_types::SESSION_TURN_COMPLETED => AgentChange::TurnCompleted {
                result: event.payload["result"].as_str().map(str::to_owned),
                result_truncated: event.payload["result_truncated"] == true,
            },
            event_types::SESSION_TURN_FAILED => AgentChange::TurnFailed {
                cause: event.payload["cause"]
                    .as_str()
                    .ok_or_else(|| malformed(event))?
                    .to_owned(),
                message: event.payload["message"]
                    .as_str()
                    .ok_or_else(|| malformed(event))?
                    .to_owned(),
            },
            _ => return Ok(()),
        };
        let agent_id = event.payload["agent_id"]
            .as_str()
            .ok_or_else(|| malformed(event))?;
        self.push(AgentId::from_string(agent_id), event.timestamp, change);
        Ok(())
    }
}

fn state_change(payload: &Value) -> Option<AgentChange> {
    let state = |field: &str| serde_json::from_value::<AgentState>(payload[field].clone()).ok();
    Some(AgentChange::StateChanged {
        from: state("from")?,
        to: state("to")?,
        reason: payload["reason"].as_str()?.to_owned(),
        failure_code: payload["failure_code"].as_str().map(str::to_owned),
    })
}

fn malformed(event: &Event) -> CortexError {
    CortexError::new(
        "event.malformed_payload",
        ErrorCategory::Internal,
        format!(
            "Event {} has no valid Agent fields for the event feed",
            event.event_type
        ),
        &event.correlation_id,
    )
}

impl CortexApi {
    /// The Agent events after the cursor `after` (all of the feed for
    /// `None`), bounded: `dropped` says how many the cursor missed.
    pub fn agent_events_as(
        &self,
        context: &CallContext,
        after: Option<u64>,
    ) -> Result<AgentEventSlice, CortexError> {
        self.run_use_case_as(context, Action::ReadAgentEvents, |correlation_id| {
            let mut slice = self.agent_events.since(after);
            if let Some(project) = self.read_scope(context, correlation_id)? {
                // A removed Agent is gone from the store, so its events stay
                // out too: an Agent reads only Agents its project still has.
                let agents = self.agents.list(correlation_id)?;
                slice.events.retain(|event| {
                    agents.iter().any(|agent| {
                        agent.agent_id() == &event.agent_id && agent.project_id() == &project
                    })
                });
            }
            Ok(slice)
        })
    }
}

#[cfg(test)]
mod tests {
    use cortex_domain::ids::{CorrelationId, EventId};
    use cortex_domain::testing::SequentialIds;
    use serde_json::json;

    use super::*;

    fn event(event_type: &'static str, payload: Value) -> Event {
        let ids = SequentialIds::new("event");
        Event {
            event_id: EventId::generate(&ids),
            event_type,
            timestamp: Timestamp::from_unix_millis(5_000),
            source: "AgentManager",
            correlation_id: CorrelationId::generate(&ids),
            payload,
        }
    }

    fn created(feed: &AgentEventFeed, agent: &str) {
        feed.on_event(&event(
            event_types::AGENT_CREATED,
            json!({"agent_id": agent}),
        ))
        .unwrap();
    }

    #[test]
    fn copies_the_agent_facts_and_ignores_every_other_event() {
        let feed = AgentEventFeed::default();

        created(&feed, "a1");
        feed.on_event(&event(
            event_types::AGENT_STATE_CHANGED,
            json!({"agent_id": "a1", "from": "STARTING", "to": "FAILED",
                   "reason": "start failed", "failure_code": "runtime.start_failed"}),
        ))
        .unwrap();
        for ignored in [
            event_types::AGENT_FAILED,
            event_types::SESSION_OPENED,
            event_types::PROCESS_STARTED,
            event_types::CORE_READY,
        ] {
            feed.on_event(&event(ignored, json!({"agent_id": "a1"})))
                .unwrap();
        }
        feed.on_event(&event(
            event_types::AGENT_REMOVED,
            json!({"agent_id": "a1"}),
        ))
        .unwrap();

        let slice = feed.since(None);
        let changes: Vec<_> = slice
            .events
            .iter()
            .map(|event| (event.seq, event.agent_id.as_str(), event.change.clone()))
            .collect();
        assert_eq!(
            changes,
            [
                (0, "a1", AgentChange::Created),
                (
                    1,
                    "a1",
                    AgentChange::StateChanged {
                        from: AgentState::Starting,
                        to: AgentState::Failed,
                        reason: "start failed".to_owned(),
                        failure_code: Some("runtime.start_failed".to_owned()),
                    }
                ),
                (2, "a1", AgentChange::Removed),
            ]
        );
        assert_eq!(
            slice.events[0].timestamp,
            Timestamp::from_unix_millis(5_000)
        );
        assert_eq!((slice.dropped, slice.next_after), (0, Some(2)));
    }

    #[test]
    fn copies_the_turn_ends_of_the_agents_sessions() {
        let feed = AgentEventFeed::default();

        feed.on_event(&event(
            event_types::SESSION_TURN_COMPLETED,
            json!({"agent_id": "a1", "session_id": "s1", "runtime_id": "r",
                   "result": "OK", "result_truncated": false}),
        ))
        .unwrap();
        feed.on_event(&event(
            event_types::SESSION_TURN_FAILED,
            json!({"agent_id": "a1", "session_id": "s1", "runtime_id": "r",
                   "cause": "interrupted", "message": "Interrupted"}),
        ))
        .unwrap();
        let broken = feed.on_event(&event(
            event_types::SESSION_TURN_FAILED,
            json!({"agent_id": "a1"}),
        ));

        let changes: Vec<_> = feed
            .since(None)
            .events
            .into_iter()
            .map(|event| event.change)
            .collect();
        assert_eq!(
            changes,
            [
                AgentChange::TurnCompleted {
                    result: Some("OK".to_owned()),
                    result_truncated: false,
                },
                AgentChange::TurnFailed {
                    cause: "interrupted".to_owned(),
                    message: "Interrupted".to_owned(),
                },
            ]
        );
        assert_eq!(broken.unwrap_err().code(), "event.malformed_payload");
    }

    #[test]
    fn a_cursor_returns_only_what_came_after_it_and_keeps_its_place_when_nothing_did() {
        let feed = AgentEventFeed::default();
        assert_eq!(feed.since(None), AgentEventSlice::default());
        created(&feed, "a1");
        created(&feed, "a2");

        let slice = feed.since(Some(0));
        assert_eq!(slice.events.len(), 1);
        assert_eq!(slice.events[0].agent_id.as_str(), "a2");
        assert_eq!(slice.next_after, Some(1));

        let nothing = feed.since(Some(1));
        assert!(nothing.events.is_empty());
        assert_eq!((nothing.dropped, nothing.next_after), (0, Some(1)));
    }

    #[test]
    fn the_feed_is_bounded_and_says_how_many_events_a_late_cursor_missed() {
        let feed = AgentEventFeed::default();
        for index in 0..CAPACITY + 10 {
            created(&feed, &format!("a{index}"));
        }

        let all = feed.since(None);
        assert_eq!(all.events.len(), CAPACITY);
        assert_eq!(all.events[0].seq, 10);
        assert_eq!(all.dropped, 10);

        let late = feed.since(Some(4));
        assert_eq!(late.dropped, 5, "events 5 to 9 are gone");
        assert_eq!(late.events.len(), CAPACITY);
    }

    #[test]
    fn a_cursor_of_another_run_reads_the_whole_feed_and_misses_nothing_of_this_run() {
        let earlier = AgentEventFeed::starting_at(Timestamp::from_unix_millis(1_000));
        created(&earlier, "a1");
        let stale = earlier.since(None).next_after.unwrap();
        assert_eq!(stale, 1_000_000);

        let feed = AgentEventFeed::starting_at(Timestamp::from_unix_millis(2_000));
        created(&feed, "a2");
        created(&feed, "a3");

        for cursor in [stale, 9_999_999] {
            let slice = feed.since(Some(cursor));
            let seqs: Vec<_> = slice.events.iter().map(|event| event.seq).collect();
            assert_eq!(seqs, [2_000_000, 2_000_001], "cursor {cursor}");
            assert_eq!(slice.dropped, 0);
            assert_eq!(slice.next_after, Some(2_000_001));
        }
    }

    #[test]
    fn a_malformed_agent_event_is_reported_and_not_copied() {
        let feed = AgentEventFeed::default();

        let missing_id = feed
            .on_event(&event(event_types::AGENT_CREATED, json!({})))
            .unwrap_err();
        let bad_state = feed
            .on_event(&event(
                event_types::AGENT_STATE_CHANGED,
                json!({"agent_id": "a1", "from": "IDLE", "to": "READY", "reason": "x"}),
            ))
            .unwrap_err();

        for error in [missing_id, bad_state] {
            assert_eq!(error.code(), "event.malformed_payload");
            assert_eq!(error.category(), ErrorCategory::Internal);
        }
        assert!(feed.since(None).events.is_empty());
    }
}
