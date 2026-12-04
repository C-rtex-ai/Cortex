# crates/cortex-bootstrap/tests/architecture.rs

- ALLOWED · constant · L15-L54 — const ALLOWED: &[(&str, &[&str])] = &[
- PRESENTATION_ONLY · constant · L57-L57 — const PRESENTATION_ONLY: &[&str] = &["tauri", "tauri-build"];
- PRESENTATION_CRATE · constant · L58-L58 — const PRESENTATION_CRATE: &str = "cortex-desktop";
- workspace_dependencies · function · L60-L92 — fn workspace_dependencies() -> BTreeMap<String, Vec<String>>
- layers_depend_only_on_what_the_dependency_rule_allows · function · L95-L123 — fn layers_depend_only_on_what_the_dependency_rule_allows()
- CLI_STRINGS · constant · L131-L176 — const CLI_STRINGS: &[&str] = &[
- production_sources · function · L183-L207 — fn production_sources(root: &Path) -> Vec<PathBuf>
- collect · function · L209-L228 — fn collect(dir: &Path, extensions: &[&str], files: &mut Vec<PathBuf>)
- cli_strings_in · function · L233-L255 — fn cli_strings_in(source: &str) -> Vec<String>
- no_cli_string_lives_outside_the_runtime_adapters · function · L258-L282 — fn no_cli_string_lives_outside_the_runtime_adapters()
- the_cli_string_check_finds_a_flag_in_production_code_only · function · L287-L297 — fn the_cli_string_check_finds_a_flag_in_production_code_only()
- the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases · function · L304-L329 — fn the_mcp_surface_never_calls_the_desktop_only_oauth_use_cases()
- DESKTOP_ONLY · constant · L305-L310 — const DESKTOP_ONLY: [&str; 4] = [
