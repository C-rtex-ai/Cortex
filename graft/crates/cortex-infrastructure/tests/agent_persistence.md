# crates/cortex-infrastructure/tests/agent_persistence.rs

- DiscardLog · struct · L24-L24 — struct DiscardLog;
- log · function · L27-L27 — fn log(&self, _record: LogRecord) {}
- Stack · struct · L31-L35 — struct Stack
- start · function · L38-L56 — fn start(data_dir: &Path, clock_millis: i64) -> Self
- collect_events · function · L59-L67 — fn collect_events(&self) -> (Arc<Mutex<Vec<Event>>>, Subscription)
- cid · function · L70-L72 — fn cid() -> CorrelationId
- draft · function · L74-L87 — fn draft() -> AgentDraft
- an_agent_keeps_its_state_definition_and_timestamps_across_a_restart · function · L90-L140 — fn an_agent_keeps_its_state_definition_and_timestamps_across_a_restart()
- events_reach_a_subscriber_through_the_real_bus_with_their_correlation_id · function · L143-L183 — fn events_reach_a_subscriber_through_the_real_bus_with_their_correlation_id()
- the_orchestrator_role_survives_a_restart_and_a_workers_record_carries_no_role · function · L189-L260 — fn the_orchestrator_role_survives_a_restart_and_a_workers_record_carries_no_role()
- an_agents_file_written_before_the_role_existed_loads_as_workers_and_a_paused_agent_persists · function · L263-L288 — fn an_agents_file_written_before_the_role_existed_loads_as_workers_and_a_paused_agent_persists()
