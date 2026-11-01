# crates/cortex-bootstrap/tests/agents.rs

- RUNTIME · constant · L21-L21 — const RUNTIME: &str = "test-runtime";
- data_dir · function · L23-L26 — fn data_dir(root: &tempfile::TempDir) -> PathBuf
- project_dir · function · L28-L32 — fn project_dir(root: &tempfile::TempDir) -> PathBuf
- without_mcp · function · L36-L46 — fn without_mcp(data_dir: &Path)
- boot · function · L48-L57 — fn boot(data_dir: &Path) -> RunningCore
- config · function · L59-L64 — fn config<const N: usize>(entries: [(&str, &str); N]) -> BTreeMap<String, String>
- create_request · function · L66-L80 — fn create_request(
- record_events · function · L83-L95 — fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription)
- published · function · L100-L108 — fn published(events: &Mutex<Vec<Event>>) -> Vec<Event>
- event_types · function · L110-L112 — fn event_types(events: &[Event]) -> Vec<&'static str>
- logged · function · L114-L120 — fn logged(data_dir: &Path) -> Vec<Value>
- projects_and_agents_persist_across_restarts · function · L123-L195 — fn projects_and_agents_persist_across_restarts()
- rejected_commands_persist_nothing_and_are_logged_once · function · L198-L259 — fn rejected_commands_persist_nothing_and_are_logged_once()
- a_shut_down_core_refuses_commands_so_it_cannot_write_into_a_data_dir_it_released · function · L262-L284 — fn a_shut_down_core_refuses_commands_so_it_cannot_write_into_a_data_dir_it_released()
- shutdown_waits_for_the_command_in_flight_and_refuses_new_ones · function · L289-L340 — fn shutdown_waits_for_the_command_in_flight_and_refuses_new_ones()
- production_start_registers_only_claude_code · function · L345-L367 — fn production_start_registers_only_claude_code()
