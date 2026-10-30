# crates/cortex-bootstrap/tests/lifecycle.rs

- data_dir · function · L13-L16 — fn data_dir(root: &tempfile::TempDir) -> PathBuf
- boot · function · L21-L34 — fn boot(data_dir: &Path) -> Result<RunningCore, CortexError>
- logged · function · L38-L45 — fn logged(data_dir: &Path) -> Vec<Value>
- events · function · L47-L52 — fn events(records: &[Value]) -> Vec<&str>
- starts_ready_then_drains_and_stops_in_order · function · L55-L95 — fn starts_ready_then_drains_and_stops_in_order()
- a_window_that_cannot_open_is_logged_as_an_error_before_the_drain · function · L98-L113 — fn a_window_that_cannot_open_is_logged_as_an_error_before_the_drain()
- the_steps_of_a_window_closing_are_logged_in_order_before_the_drain · function · L116-L141 — fn the_steps_of_a_window_closing_are_logged_in_order_before_the_drain()
- a_close_that_stalls_is_logged_as_an_error_before_the_drain · function · L144-L165 — fn a_close_that_stalls_is_logged_as_an_error_before_the_drain()
- shutdown_is_idempotent_even_when_called_concurrently · function · L168-L187 — fn shutdown_is_idempotent_even_when_called_concurrently()
- second_instance_on_the_same_data_dir_is_refused · function · L190-L205 — fn second_instance_on_the_same_data_dir_is_refused()
- invalid_config_fails_startup_with_an_actionable_error_and_releases_the_lock · function · L208-L235 — fn invalid_config_fails_startup_with_an_actionable_error_and_releases_the_lock()
- a_config_set_aside_keeps_what_the_user_wrote_and_frees_its_place · function · L240-L257 — fn a_config_set_aside_keeps_what_the_user_wrote_and_frees_its_place()
