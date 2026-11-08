# crates/cortex-bootstrap/tests/architecture.rs

- ALLOWED · constant · L15-L48 — const ALLOWED: &[(&str, &[&str])] = &[
- PRESENTATION_ONLY · constant · L51-L51 — const PRESENTATION_ONLY: &[&str] = &["tauri", "tauri-build"];
- PRESENTATION_CRATE · constant · L52-L52 — const PRESENTATION_CRATE: &str = "cortex-desktop";
- workspace_dependencies · function · L54-L86 — fn workspace_dependencies() -> BTreeMap<String, Vec<String>>
- layers_depend_only_on_what_the_dependency_rule_allows · function · L89-L117 — fn layers_depend_only_on_what_the_dependency_rule_allows()
- CLI_STRINGS · constant · L125-L165 — const CLI_STRINGS: &[&str] = &[
- production_sources · function · L172-L196 — fn production_sources(root: &Path) -> Vec<PathBuf>
- collect · function · L198-L217 — fn collect(dir: &Path, extensions: &[&str], files: &mut Vec<PathBuf>)
- cli_strings_in · function · L222-L244 — fn cli_strings_in(source: &str) -> Vec<String>
- no_cli_string_lives_outside_the_runtime_adapters · function · L247-L271 — fn no_cli_string_lives_outside_the_runtime_adapters()
- the_cli_string_check_finds_a_flag_in_production_code_only · function · L276-L286 — fn the_cli_string_check_finds_a_flag_in_production_code_only()
- the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases · function · L293-L318 — fn the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases()
- DESKTOP_ONLY · constant · L294-L299 — const DESKTOP_ONLY: [&str; 4] = [
