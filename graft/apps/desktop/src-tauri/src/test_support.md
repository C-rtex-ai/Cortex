# apps/desktop/src-tauri/src/test_support.rs

- Harness · struct · L16-L22 — pub struct Harness
- start · function · L25-L27 — pub fn start() -> Self
- start_with_config · function · L33-L55 — pub fn start_with_config(config: impl FnOnce(&Path) -> Option<Value>) -> Self
- state · function · L57-L59 — pub fn state(&self) -> State<'_, CoreState>
- api · function · L61-L63 — pub fn api(&self) -> &CortexApi
- project_dir · function · L66-L70 — pub fn project_dir(&self) -> PathBuf
- missing_dir · function · L72-L74 — pub fn missing_dir(&self) -> PathBuf
- data_dir · function · L76-L78 — pub fn data_dir(&self) -> PathBuf
- other_workspace · function · L81-L90 — pub fn other_workspace(&self, name: &str) -> PathBuf
- drop · function · L94-L100 — fn drop(&mut self)
