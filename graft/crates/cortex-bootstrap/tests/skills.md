# crates/cortex-bootstrap/tests/skills.rs

- RUNTIME · constant · L19-L19 — const RUNTIME: &str = "skills-runtime";
- PATIENCE · constant · L20-L20 — const PATIENCE: Duration = Duration::from_secs(20);
- Booted · struct · L22-L27 — struct Booted
- boot · function · L29-L55 — fn boot(data_dir: &Path) -> Booted
- rpc · function · L58-L77 — fn rpc(&self, token: &str, method: &str, params: Value) -> Value
- list_skills · function · L80-L88 — fn list_skills(&self, token: &str, arguments: Value) -> Value
- write_skill · function · L91-L107 — fn write_skill(dir: &Path, folder: &str, scope: Value, content: &str) -> PathBuf
- delivered · function · L109-L114 — fn delivered(runtime: &FakeRuntime, start: usize) -> Vec<(String, PathBuf)>
- states · function · L116-L128 — fn states(listed: &Value) -> Vec<(String, String)>
- skills_on_disk_reach_the_runtime_only_once_enabled_and_the_decisions_survive_a_restart · function · L131-L295 — fn skills_on_disk_reach_the_runtime_only_once_enabled_and_the_decisions_survive_a_restart()
