# crates/cortex-infrastructure/tests/agent_persistence.rs

- DiscardLog · struct · L24-L24 — struct DiscardLog;
- log · function · L27-L27 — fn log(&self, _record: LogRecord) {}
- Stack · struct · L31-L35 — struct Stack
- start · function · L38-L56 — fn start(data_dir: &Path, clock_millis: i64) -> Self
- collect_events · function · L59-L67 — fn collect_events(&self) -> (Arc<Mutex<Vec<Event>>>, Subscription)
- cid · function · L70-L72 — fn cid() -> CorrelationId
- draft · function · L74-L86 — fn draft() -> AgentDraft
- an_agent_keeps_its_state_definition_and_timestamps_across_a_restart · function · L89-L139 — fn an_agent_keeps_its_state_definition_and_timestamps_across_a_restart()
- events_reach_a_subscriber_through_the_real_bus_with_their_correlation_id · function · L142-L182 — fn events_reach_a_subscriber_through_the_real_bus_with_their_correlation_id()
