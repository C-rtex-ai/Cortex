# apps/desktop/src-tauri/src/test_support.rs

- Harness · struct · L16-L22 — pub struct Harness
- start · function · L25-L27 — pub fn start() -> Self
- start_with_config · function · L33-L61 — pub fn start_with_config(config: impl FnOnce(&Path) -> Option<Value>) -> Self
- state · function · L63-L65 — pub fn state(&self) -> State<'_, CoreState>
- api · function · L67-L69 — pub fn api(&self) -> &CortexApi
- mcp · function · L73-L86 — pub fn mcp(&self) -> (u16, String)
- project_dir · function · L89-L93 — pub fn project_dir(&self) -> PathBuf
- missing_dir · function · L95-L97 — pub fn missing_dir(&self) -> PathBuf
- data_dir · function · L99-L101 — pub fn data_dir(&self) -> PathBuf
- other_workspace · function · L104-L113 — pub fn other_workspace(&self, name: &str) -> PathBuf
- drop · function · L117-L123 — fn drop(&mut self)
