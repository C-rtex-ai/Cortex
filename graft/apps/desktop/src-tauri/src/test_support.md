# apps/desktop/src-tauri/src/test_support.rs

- Harness · struct · L16-L22 — pub struct Harness
- start · function · L25-L27 — pub fn start() -> Self
- start_with_config · function · L33-L61 — pub fn start_with_config(config: impl FnOnce(&Path) -> Option<Value>) -> Self
- state · function · L63-L65 — pub fn state(&self) -> State<'_, CoreState>
- api · function · L67-L69 — pub fn api(&self) -> &CortexApi
- project_dir · function · L72-L76 — pub fn project_dir(&self) -> PathBuf
- missing_dir · function · L78-L80 — pub fn missing_dir(&self) -> PathBuf
- data_dir · function · L82-L84 — pub fn data_dir(&self) -> PathBuf
- other_workspace · function · L87-L96 — pub fn other_workspace(&self, name: &str) -> PathBuf
- drop · function · L100-L106 — fn drop(&mut self)
