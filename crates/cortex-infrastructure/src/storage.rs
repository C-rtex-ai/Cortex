use std::path::PathBuf;
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde_json::{Map, Value};

pub const CORRUPT_RECORD: &str = "storage.corrupt_record";
pub const UNSUPPORTED_SCHEMA_VERSION: &str = "storage.unsupported_schema_version";

const SCHEMA_VERSION_FIELD: &str = "schema_version";
const UTF8_BOM: &[u8] = b"\xEF\xBB\xBF";

/// Whether `bytes` could be a record: a JSON object, with or without a UTF-8
/// BOM. Anything else is what `read_record` reports as `CORRUPT_RECORD`.
pub fn is_json_object(bytes: &[u8]) -> bool {
    let json = bytes.strip_prefix(UTF8_BOM).unwrap_or(bytes);
    serde_json::from_slice::<Value>(json).is_ok_and(|value| value.is_object())
}

/// Records stored as one JSON file per key (`<root>/<key>.json`), each written
/// atomically through the `FilesystemPort` and stamped with `schema_version`.
pub struct FileStorage {
    root: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
}

impl FileStorage {
    pub fn new(root: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self { root, filesystem }
    }

    /// Location of the record on disk, for operator-facing messages.
    pub fn record_path(&self, key: &str) -> PathBuf {
        self.root.join(format!("{key}.json"))
    }

    fn checked_record_path(
        &self,
        key: &str,
        correlation_id: &CorrelationId,
    ) -> Result<PathBuf, CortexError> {
        let valid = !key.is_empty()
            && key
                .chars()
                .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_');
        if valid {
            Ok(self.record_path(key))
        } else {
            Err(CortexError::new(
                "storage.invalid_key",
                ErrorCategory::Internal,
                format!("\"{key}\" is not a valid record key (allowed: A-Z, a-z, 0-9, '-', '_')"),
                correlation_id,
            ))
        }
    }
}

impl StoragePort for FileStorage {
    fn read_record(
        &self,
        key: &str,
        schema_version: u32,
        correlation_id: &CorrelationId,
    ) -> Result<Option<Value>, CortexError> {
        let path = self.checked_record_path(key, correlation_id)?;
        let Some(bytes) = self.filesystem.read_file(&path, correlation_id)? else {
            return Ok(None);
        };
        let corrupt = |reason: String| {
            CortexError::new(
                CORRUPT_RECORD,
                ErrorCategory::Integration,
                format!("{} is not a valid record: {reason}", path.display()),
                correlation_id,
            )
            .with_remediation(
                "Move the file aside to start without it, fix it by hand, or restore it from a backup.",
            )
        };
        // Windows editors and PowerShell 5.1 often save UTF-8 with a BOM (§47.6).
        let json = bytes.strip_prefix(UTF8_BOM).unwrap_or(&bytes);
        let value: Value = serde_json::from_slice(json)
            .map_err(|error| corrupt(error.to_string()).with_cause(error))?;
        let Value::Object(mut fields) = value else {
            return Err(corrupt("expected a JSON object".to_owned()));
        };
        match fields.remove(SCHEMA_VERSION_FIELD) {
            Some(Value::Number(found)) if found.as_u64() == Some(u64::from(schema_version)) => {
                Ok(Some(Value::Object(fields)))
            }
            found => {
                let found = found.map_or_else(|| "none".to_owned(), |value| value.to_string());
                Err(CortexError::new(
                    UNSUPPORTED_SCHEMA_VERSION,
                    ErrorCategory::Integration,
                    format!(
                        "{} has schema_version {found}, but this version of Cortex reads schema_version {schema_version}",
                        path.display()
                    ),
                    correlation_id,
                )
                .with_remediation(
                    "Use the Cortex version that wrote this record, or restore a backup written by this version.",
                ))
            }
        }
    }

    fn write_record(
        &self,
        key: &str,
        schema_version: u32,
        fields: &Value,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let path = self.checked_record_path(key, correlation_id)?;
        let invalid_fields = |reason: &str| {
            CortexError::new(
                "storage.invalid_record",
                ErrorCategory::Internal,
                format!("Record \"{key}\" cannot be stored: {reason}"),
                correlation_id,
            )
        };
        let Value::Object(fields) = fields else {
            return Err(invalid_fields("fields must be a JSON object"));
        };
        if fields.contains_key(SCHEMA_VERSION_FIELD) {
            return Err(invalid_fields("schema_version is reserved for the storage"));
        }
        let mut record = Map::with_capacity(fields.len() + 1);
        record.insert(SCHEMA_VERSION_FIELD.to_owned(), Value::from(schema_version));
        record.extend(
            fields
                .iter()
                .map(|(name, value)| (name.clone(), value.clone())),
        );
        let mut contents = serde_json::to_vec_pretty(&Value::Object(record))
            .map_err(|error| invalid_fields(&error.to_string()).with_cause(error))?;
        contents.push(b'\n');
        self.filesystem
            .write_file_atomic(&path, &contents, correlation_id)
    }
}

#[cfg(test)]
mod tests {
    use std::error::Error as _;
    use std::fs;
    use std::path::Path;

    use cortex_domain::ports::IdPort;
    use serde_json::json;

    use super::*;
    use crate::filesystem::LocalFilesystem;

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-storage".to_owned()
        }
    }

    fn correlation_id() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn storage(root: &std::path::Path) -> FileStorage {
        FileStorage::new(root.to_path_buf(), Arc::new(LocalFilesystem))
    }

    #[test]
    fn persists_every_record_with_its_schema_version() {
        let dir = tempfile::tempdir().unwrap();
        let storage = storage(dir.path());

        storage
            .write_record("settings", 1, &json!({"name": "cortex"}), &correlation_id())
            .unwrap();

        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("settings.json")).unwrap()).unwrap();
        assert_eq!(on_disk, json!({"schema_version": 1, "name": "cortex"}));
        let read = storage
            .read_record("settings", 1, &correlation_id())
            .unwrap();
        assert_eq!(read, Some(json!({"name": "cortex"})));
    }

    #[test]
    fn missing_record_reads_as_none() {
        let dir = tempfile::tempdir().unwrap();

        let read = storage(dir.path())
            .read_record("settings", 1, &correlation_id())
            .unwrap();

        assert_eq!(read, None);
    }

    #[test]
    fn unknown_schema_version_is_a_structured_error() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version": 99, "name": "x"}"#,
        )
        .unwrap();

        let error = storage(dir.path())
            .read_record("settings", 1, &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), UNSUPPORTED_SCHEMA_VERSION);
        assert!(error.message().contains("schema_version 99"));
        assert!(error.message().contains("schema_version 1"));
        assert!(error.remediation().is_some());
        assert_eq!(error.correlation_id(), &correlation_id());
    }

    #[test]
    fn record_without_schema_version_is_rejected() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("settings.json"), r#"{"name": "x"}"#).unwrap();

        let error = storage(dir.path())
            .read_record("settings", 1, &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), UNSUPPORTED_SCHEMA_VERSION);
        assert!(error.message().contains("schema_version none"));
    }

    #[test]
    fn truncated_record_is_reported_as_corrupt_with_its_cause() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(
            dir.path().join("settings.json"),
            r#"{"schema_version": 1, "na"#,
        )
        .unwrap();

        let error = storage(dir.path())
            .read_record("settings", 1, &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), CORRUPT_RECORD);
        assert!(error.source().is_some());
    }

    /// Real filesystem whose atomic writes are interrupted midway, the way a
    /// crash would: half of the content lands in a temporary file and the
    /// write never completes.
    struct InterruptedWrites;

    impl FilesystemPort for InterruptedWrites {
        fn create_dir_all(
            &self,
            path: &Path,
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            LocalFilesystem.create_dir_all(path, correlation_id)
        }

        fn is_directory(
            &self,
            path: &Path,
            correlation_id: &CorrelationId,
        ) -> Result<bool, CortexError> {
            LocalFilesystem.is_directory(path, correlation_id)
        }

        fn read_file(
            &self,
            path: &Path,
            correlation_id: &CorrelationId,
        ) -> Result<Option<Vec<u8>>, CortexError> {
            LocalFilesystem.read_file(path, correlation_id)
        }

        fn write_file_atomic(
            &self,
            path: &Path,
            contents: &[u8],
            correlation_id: &CorrelationId,
        ) -> Result<(), CortexError> {
            fs::write(
                path.with_extension("json.partial.tmp"),
                &contents[..contents.len() / 2],
            )
            .unwrap();
            Err(CortexError::new(
                "filesystem.write_failed",
                ErrorCategory::Integration,
                "simulated interruption",
                correlation_id,
            ))
        }
    }

    #[test]
    fn interrupted_write_leaves_the_previous_record_intact_and_readable() {
        let dir = tempfile::tempdir().unwrap();
        let storage = storage(dir.path());
        storage
            .write_record("settings", 1, &json!({"name": "before"}), &correlation_id())
            .unwrap();

        let interrupted = FileStorage::new(dir.path().to_path_buf(), Arc::new(InterruptedWrites));
        let error = interrupted
            .write_record("settings", 1, &json!({"name": "after"}), &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), "filesystem.write_failed");
        let read = storage
            .read_record("settings", 1, &correlation_id())
            .unwrap();
        assert_eq!(read, Some(json!({"name": "before"})));
        storage
            .write_record("settings", 1, &json!({"name": "after"}), &correlation_id())
            .unwrap();
        let read = storage
            .read_record("settings", 1, &correlation_id())
            .unwrap();
        assert_eq!(read, Some(json!({"name": "after"})));
    }

    #[test]
    fn accepts_records_saved_as_utf8_with_bom() {
        let dir = tempfile::tempdir().unwrap();
        let mut contents = UTF8_BOM.to_vec();
        contents.extend_from_slice(br#"{"schema_version": 1, "name": "edited"}"#);
        fs::write(dir.path().join("settings.json"), contents).unwrap();

        let read = storage(dir.path())
            .read_record("settings", 1, &correlation_id())
            .unwrap();

        assert_eq!(read, Some(json!({"name": "edited"})));
    }

    #[test]
    fn rejects_keys_that_could_escape_the_storage_root() {
        let dir = tempfile::tempdir().unwrap();

        let error = storage(dir.path())
            .write_record(r"..\settings", 1, &json!({}), &correlation_id())
            .unwrap_err();

        assert_eq!(error.code(), "storage.invalid_key");
    }

    #[test]
    fn schema_version_is_reserved_for_the_storage() {
        let dir = tempfile::tempdir().unwrap();

        let error = storage(dir.path())
            .write_record(
                "settings",
                1,
                &json!({"schema_version": 2}),
                &correlation_id(),
            )
            .unwrap_err();

        assert_eq!(error.code(), "storage.invalid_record");
    }
}
