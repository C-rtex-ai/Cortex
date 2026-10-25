//! Reads `hooks.json` and `behaviors.json` from the data directory at boot
//! (TODO S11, ADR 0016). A missing file means none. A file that cannot be
//! read, is not JSON or has another `schema_version` applies nothing and is
//! reported in its catalog; it never stops the Core (I-L5). Each entry is
//! validated on its own by the Domain.

use cortex_domain::behavior::{BehaviorCatalog, SCHEMA_VERSION};
use cortex_domain::hook::HookCatalog;
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::StoragePort;

/// Storage key of `hooks.json`.
pub const HOOKS_RECORD: &str = "hooks";
/// Storage key of `behaviors.json`.
pub const BEHAVIORS_RECORD: &str = "behaviors";

pub fn load_hooks(storage: &dyn StoragePort, correlation_id: &CorrelationId) -> HookCatalog {
    match storage.read_record(HOOKS_RECORD, SCHEMA_VERSION, correlation_id) {
        Ok(None) => HookCatalog::default(),
        Ok(Some(fields)) => HookCatalog::parse(&fields),
        Err(error) => HookCatalog::unreadable(error.message()),
    }
}

pub fn load_behaviors(
    storage: &dyn StoragePort,
    correlation_id: &CorrelationId,
) -> BehaviorCatalog {
    match storage.read_record(BEHAVIORS_RECORD, SCHEMA_VERSION, correlation_id) {
        Ok(None) => BehaviorCatalog::default(),
        Ok(Some(fields)) => BehaviorCatalog::parse(&fields),
        Err(error) => BehaviorCatalog::unreadable(error.message()),
    }
}

#[cfg(test)]
mod tests {
    use std::fs;
    use std::sync::Arc;

    use cortex_domain::testing::SequentialIds;
    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;
    use crate::storage::FileStorage;

    fn storage(data: &TempDir) -> FileStorage {
        FileStorage::new(data.path().to_path_buf(), Arc::new(LocalFilesystem))
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&SequentialIds::new("corr"))
    }

    #[test]
    fn missing_files_mean_no_hook_and_no_behavior() {
        let data = TempDir::new().unwrap();

        assert_eq!(load_hooks(&storage(&data), &cid()), HookCatalog::default());
        assert_eq!(
            load_behaviors(&storage(&data), &cid()),
            BehaviorCatalog::default()
        );
    }

    #[test]
    fn valid_files_are_read_with_a_bom_and_bad_entries_are_reported_beside_good_ones() {
        let data = TempDir::new().unwrap();
        fs::write(
            data.path().join("hooks.json"),
            "\u{feff}{\"schema_version\": 1, \"hooks\": [\
               {\"name\": \"done\", \"scope\": \"global\", \"trigger\": \"task.completed\",\
                \"action\": {\"type\": \"notify\", \"message\": \"done\"}},\
               {\"name\": \"shell\", \"scope\": \"global\", \"trigger\": \"task.completed\",\
                \"action\": {\"type\": \"run_command\", \"command\": \"x\"}}]}",
        )
        .unwrap();
        fs::write(
            data.path().join("behaviors.json"),
            r#"{"schema_version": 1, "behaviors": [
                {"name": "retry", "scope": "global", "retry": {"max_retries": 3}}]}"#,
        )
        .unwrap();

        let hooks = load_hooks(&storage(&data), &cid());
        let behaviors = load_behaviors(&storage(&data), &cid());

        assert_eq!(hooks.hooks().len(), 1);
        assert_eq!(hooks.invalid().len(), 1);
        assert_eq!(behaviors.resolve(None, None).max_retries.value, 3);
    }

    #[test]
    fn an_unreadable_file_or_another_schema_version_applies_nothing_and_says_why() {
        let data = TempDir::new().unwrap();
        fs::write(data.path().join("hooks.json"), "{ not json").unwrap();
        fs::write(
            data.path().join("behaviors.json"),
            r#"{"schema_version": 2, "behaviors": []}"#,
        )
        .unwrap();

        let hooks = load_hooks(&storage(&data), &cid());
        let behaviors = load_behaviors(&storage(&data), &cid());

        assert!(hooks.hooks().is_empty());
        assert_eq!(hooks.invalid()[0].index, None);
        assert!(hooks.invalid()[0].problem.contains("not a valid record"));
        assert!(behaviors.behaviors().is_empty());
        assert!(behaviors.invalid()[0].problem.contains("schema_version"));
    }
}
