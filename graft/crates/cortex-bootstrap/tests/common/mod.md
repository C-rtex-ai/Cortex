# crates/cortex-bootstrap/tests/common/mod.rs

- VERIFIED_PROJECT · constant · L8-L8 — pub const VERIFIED_PROJECT: &str = "verified-project";
- seed_verified_project · function · L15-L17 — pub fn seed_verified_project(data_dir: &Path, project_dir: &Path)
- seed_project · function · L22-L43 — pub fn seed_project(data_dir: &Path, project_dir: &Path, verification: Value)
- cortex_command · function · L49-L71 — pub fn cortex_command() -> &'static Path
- BUILT · constant · L54-L54 — static BUILT: OnceLock<PathBuf> = OnceLock::new();
