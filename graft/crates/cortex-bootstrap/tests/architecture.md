# crates/cortex-bootstrap/tests/architecture.rs

- ALLOWED · constant · L15-L45 — const ALLOWED: &[(&str, &[&str])] = &[
- PRESENTATION_ONLY · constant · L48-L48 — const PRESENTATION_ONLY: &[&str] = &["tauri", "tauri-build"];
- PRESENTATION_CRATE · constant · L49-L49 — const PRESENTATION_CRATE: &str = "cortex-desktop";
- workspace_dependencies · function · L51-L83 — fn workspace_dependencies() -> BTreeMap<String, Vec<String>>
- layers_depend_only_on_what_the_dependency_rule_allows · function · L86-L114 — fn layers_depend_only_on_what_the_dependency_rule_allows()
- CLI_STRINGS · constant · L122-L161 — const CLI_STRINGS: &[&str] = &[
- production_sources · function · L168-L192 — fn production_sources(root: &Path) -> Vec<PathBuf>
- collect · function · L194-L213 — fn collect(dir: &Path, extensions: &[&str], files: &mut Vec<PathBuf>)
- cli_strings_in · function · L218-L240 — fn cli_strings_in(source: &str) -> Vec<String>
- no_cli_string_lives_outside_the_runtime_adapters · function · L243-L267 — fn no_cli_string_lives_outside_the_runtime_adapters()
- the_cli_string_check_finds_a_flag_in_production_code_only · function · L272-L282 — fn the_cli_string_check_finds_a_flag_in_production_code_only()
- the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases · function · L289-L314 — fn the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases()
- DESKTOP_ONLY · constant · L290-L295 — const DESKTOP_ONLY: [&str; 4] = [
