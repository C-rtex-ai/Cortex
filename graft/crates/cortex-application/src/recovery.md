# crates/cortex-application/src/recovery.rs

- MODULE · constant · L22-L22 — const MODULE: &str = "application.recovery";
- SOURCE · constant · L24-L24 — const SOURCE: &str = "Recovery";
- RecoveryReport · struct · L28-L40 — pub struct RecoveryReport
- recover · function · L56-L73 — pub fn recover(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError>
- reconcile · function · L75-L150 — fn reconcile(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError>
- tests · module · L154-L378 — mod tests
- cid · function · L165-L167 — fn cid() -> CorrelationId
- left_in · function · L170-L205 — fn left_in(fixture: &Fixture, name: &str, state: AgentState) -> Agent
- stored · function · L207-L209 — fn stored(fixture: &Fixture, agent: &Agent) -> Agent
- the_console_of_each_agent_shows_the_earlier_run_then_the_restart · function · L214-L254 — fn the_console_of_each_agent_shows_the_earlier_run_then_the_restart()
- agents_left_active_crash_with_the_cause_and_the_others_are_left_alone · function · L257-L311 — fn agents_left_active_crash_with_the_cause_and_the_others_are_left_alone()
- recovery_is_idempotent_and_publishes_one_summary_per_run · function · L314-L351 — fn recovery_is_idempotent_and_publishes_one_summary_per_run()
- recovery_runs_only_while_the_core_is_starting · function · L354-L364 — fn recovery_runs_only_while_the_core_is_starting()
- an_unreadable_process_record_fails_the_recovery_before_any_agent_changes · function · L367-L377 — fn an_unreadable_process_record_fails_the_recovery_before_any_agent_changes()
