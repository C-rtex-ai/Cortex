# crates/cortex-infrastructure/src/policies.rs

- HOOKS_RECORD · constant · L13-L13 — pub const HOOKS_RECORD: &str = "hooks";
- BEHAVIORS_RECORD · constant · L15-L15 — pub const BEHAVIORS_RECORD: &str = "behaviors";
- load_hooks · function · L17-L23 — pub fn load_hooks(storage: &dyn StoragePort, correlation_id: &CorrelationId) -> HookCatalog
- load_behaviors · function · L25-L34 — pub fn load_behaviors(
- tests · module · L37-L113 — mod tests
- storage · function · L48-L50 — fn storage(data: &TempDir) -> FileStorage
- cid · function · L52-L54 — fn cid() -> CorrelationId
- missing_files_mean_no_hook_and_no_behavior · function · L57-L65 — fn missing_files_mean_no_hook_and_no_behavior()
- valid_files_are_read_with_a_bom_and_bad_entries_are_reported_beside_good_ones · function · L68-L92 — fn valid_files_are_read_with_a_bom_and_bad_entries_are_reported_beside_good_ones()
- an_unreadable_file_or_another_schema_version_applies_nothing_and_says_why · function · L95-L112 — fn an_unreadable_file_or_another_schema_version_applies_nothing_and_says_why()
