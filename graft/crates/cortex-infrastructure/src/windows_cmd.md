# crates/cortex-infrastructure/src/windows_cmd.rs

- is_batch_file · function · L23-L29 — pub fn is_batch_file(path: &Path) -> bool
- command_line · function · L33-L68 — pub fn command_line(script: &Path, args: &[String]) -> Result<String, String>
- system_cmd · function · L72-L96 — pub fn system_cmd() -> io::Result<PathBuf>
- system_cmd · function · L99-L104 — pub fn system_cmd() -> io::Result<PathBuf>
- tests · module · L107-L175 — mod tests
- args · function · L110-L112 — fn args(values: &[&str]) -> Vec<String>
- only_cmd_and_bat_files_are_batch_files · function · L115-L121 — fn only_cmd_and_bat_files_are_batch_files()
- the_line_quotes_the_script_and_each_argument_with_a_blank · function · L124-L138 — fn the_line_quotes_the_script_and_each_argument_with_a_blank()
- anything_cmd_would_interpret_is_refused · function · L141-L159 — fn anything_cmd_would_interpret_is_refused()
- the_interpreter_is_the_system_cmd · function · L163-L174 — fn the_interpreter_is_the_system_cmd()
