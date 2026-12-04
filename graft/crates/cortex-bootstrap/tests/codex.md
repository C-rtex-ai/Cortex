# crates/cortex-bootstrap/tests/codex.rs

- CLI_TIMEOUT · constant · L22-L22 — const CLI_TIMEOUT: Duration = Duration::from_secs(180);
- Setup · struct · L24-L26 — struct Setup
- new · function · L29-L33 — fn new() -> Self
- options · function · L38-L49 — fn options(&self) -> BootOptions
- project_dir · function · L51-L55 — fn project_dir(&self) -> PathBuf
- record_events · function · L58-L70 — fn record_events(core: &RunningCore) -> (Arc<Mutex<Vec<Event>>>, Subscription)
- count · function · L72-L79 — fn count(events: &Mutex<Vec<Event>>, event_type: &str) -> usize
- turn_result · function · L82-L89 — fn turn_result(events: &Mutex<Vec<Event>>, n: usize) -> Option<String>
- failure_of · function · L92-L99 — fn failure_of(events: &Mutex<Vec<Event>>) -> String
- wait_until · function · L101-L107 — fn wait_until(what: &str, mut done: impl FnMut() -> bool)
- real_codex_remembers_across_turns_runs_no_process_between_them_and_stops_clean · function · L114-L215 — fn real_codex_remembers_across_turns_runs_no_process_between_them_and_stops_clean()
