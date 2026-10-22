# crates/cortex-bootstrap/tests/opencode.rs

- RUNTIME · constant · L27-L27 — const RUNTIME: &str = "opencode";
- MODEL · constant · L29-L29 — const MODEL: &str = "opencode/big-pickle";
- CLI_TIMEOUT · constant · L30-L30 — const CLI_TIMEOUT: Duration = Duration::from_secs(180);
- Setup · struct · L32-L34 — struct Setup
- new · function · L37-L41 — fn new() -> Self
- options · function · L46-L57 — fn options(&self) -> BootOptions
- project_dir · function · L59-L63 — fn project_dir(&self) -> PathBuf
- boot · function · L66-L90 — fn boot(&self) -> (RunningCore, Project, cortex_application::Agent)
- record_events · function · L93-L105 — fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription)
- count · function · L107-L114 — fn count(events: &Mutex<Vec<Event>>, event_type: &str) -> usize
- started_pid · function · L116-L124 — fn started_pid(events: &Mutex<Vec<Event>>) -> u32
- wait_until · function · L126-L132 — fn wait_until(what: &str, mut done: impl FnMut() -> bool)
- wait_for_turns · function · L136-L146 — fn wait_for_turns(events: &Mutex<Vec<Event>>, turns: usize)
- stdout_lines · function · L148-L157 — fn stdout_lines(core: &RunningCore, agent: &cortex_application::Agent) -> Vec<String>
- pid_is_running · function · L160-L170 — fn pid_is_running(pid: u32) -> bool
- real_opencode_answers_two_turns_on_one_session_and_stops_without_leftovers · function · L176-L222 — fn real_opencode_answers_two_turns_on_one_session_and_stops_without_leftovers()
- real_opencode_is_denied_a_file_edit_and_the_turn_still_completes · function · L229-L261 — fn real_opencode_is_denied_a_file_edit_and_the_turn_still_completes()
