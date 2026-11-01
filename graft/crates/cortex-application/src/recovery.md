# crates/cortex-application/src/recovery.rs

- MODULE · constant · L22-L22 — const MODULE: &str = "application.recovery";
- SOURCE · constant · L24-L24 — const SOURCE: &str = "Recovery";
- RecoveryReport · struct · L28-L40 — pub struct RecoveryReport
- recover · function · L56-L73 — pub fn recover(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError>
- reconcile · function · L75-L147 — fn reconcile(&self, correlation_id: &CorrelationId) -> Result<RecoveryReport, CortexError>
- tests · module · L151-L381 — mod tests
- cid · function · L162-L164 — fn cid() -> CorrelationId
- left_in · function · L167-L204 — fn left_in(fixture: &Fixture, name: &str, state: AgentState) -> Agent
- stored · function · L206-L208 — fn stored(fixture: &Fixture, agent: &Agent) -> Agent
- the_console_of_each_agent_shows_the_earlier_run_then_the_restart · function · L213-L253 — fn the_console_of_each_agent_shows_the_earlier_run_then_the_restart()
- agents_left_active_crash_with_the_cause_and_the_others_are_left_alone · function · L256-L314 — fn agents_left_active_crash_with_the_cause_and_the_others_are_left_alone()
- recovery_is_idempotent_and_publishes_one_summary_per_run · function · L317-L354 — fn recovery_is_idempotent_and_publishes_one_summary_per_run()
- recovery_runs_only_while_the_core_is_starting · function · L357-L367 — fn recovery_runs_only_while_the_core_is_starting()
- an_unreadable_process_record_fails_the_recovery_before_any_agent_changes · function · L370-L380 — fn an_unreadable_process_record_fails_the_recovery_before_any_agent_changes()
