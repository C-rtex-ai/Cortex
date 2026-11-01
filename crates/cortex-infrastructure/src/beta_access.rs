//! The beta access token of this install: the activation code of the beta page, which Cortex asks for the first time
//! it starts. It is kept sealed with DPAPI for this Windows user, like the MCP token (SEC-002), so it is never in the
//! clear on disk. It is kept as `beta_access.json` beside the preferences in the default data directory.

use std::path::PathBuf;
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{FilesystemPort, StoragePort};
use serde_json::json;

use crate::dpapi;
use crate::ids::UuidV7Ids;
use crate::storage::{CORRUPT_RECORD, FileStorage};

/// Storage key of `beta_access.json`.
pub const BETA_ACCESS_RECORD: &str = "beta_access";
const SCHEMA_VERSION: u32 = 1;
/// The length of a beta access token, which the beta service issues as base64url.
const TOKEN_CHARS: usize = 43;

pub struct BetaAccessStore {
    dir: PathBuf,
    filesystem: Arc<dyn FilesystemPort>,
    storage: FileStorage,
}

impl BetaAccessStore {
    /// The token kept in `dir` (the default data directory).
    pub fn new(dir: PathBuf, filesystem: Arc<dyn FilesystemPort>) -> Self {
        Self {
            storage: FileStorage::new(dir.clone(), Arc::clone(&filesystem)),
            dir,
            filesystem,
        }
    }

    /// The saved token, or `None` before the first activation. A record that cannot be opened is an error, and it is
    /// left as it is.
    pub fn load(&self) -> Result<Option<String>, CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        let Some(fields) =
            self.storage
                .read_record(BETA_ACCESS_RECORD, SCHEMA_VERSION, correlation_id)?
        else {
            return Ok(None);
        };
        let token = fields["access_token"]
            .as_str()
            .ok_or_else(|| corrupt(correlation_id))
            .and_then(|sealed| dpapi::unseal(sealed).map_err(|_| corrupt(correlation_id)))?;
        if !well_formed(&token) {
            return Err(corrupt(correlation_id));
        }
        Ok(Some(token))
    }

    /// Keeps `token` sealed, in place of any earlier one. Only a token of the beta service's form is kept.
    pub fn save(&self, token: &str) -> Result<(), CortexError> {
        let correlation_id = &CorrelationId::generate(&UuidV7Ids);
        if !well_formed(token) {
            return Err(CortexError::new(
                "beta.token_invalid",
                ErrorCategory::User,
                format!(
                    "The activation code must be {TOKEN_CHARS} characters of letters, digits, '-' and '_'"
                ),
                correlation_id,
            ));
        }
        let sealed = dpapi::seal(token).map_err(|error| {
            CortexError::new(
                "beta.token_not_sealed",
                ErrorCategory::Integration,
                "The activation code could not be sealed for this Windows user",
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.filesystem.create_dir_all(&self.dir, correlation_id)?;
        self.storage.write_record(
            BETA_ACCESS_RECORD,
            SCHEMA_VERSION,
            &json!({ "access_token": sealed }),
            correlation_id,
        )
    }
}

fn well_formed(token: &str) -> bool {
    token.len() == TOKEN_CHARS
        && token
            .bytes()
            .all(|byte| byte.is_ascii_alphanumeric() || byte == b'-' || byte == b'_')
}

fn corrupt(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        CORRUPT_RECORD,
        ErrorCategory::Integration,
        "The saved activation code cannot be read by this Windows user",
        correlation_id,
    )
    .with_remediation("Enter the activation code again, from the beta page.")
}

#[cfg(test)]
mod tests {
    use std::fs;

    use tempfile::TempDir;

    use super::*;
    use crate::filesystem::LocalFilesystem;

    const TOKEN: &str = "AbCdEfGhIjKlMnOpQrStUvWxYz0123456789_-abcde";

    fn store(dir: &std::path::Path) -> BetaAccessStore {
        BetaAccessStore::new(dir.to_path_buf(), Arc::new(LocalFilesystem))
    }

    #[test]
    fn nothing_is_saved_before_the_first_activation() {
        let dir = TempDir::new().unwrap();
        assert_eq!(store(dir.path()).load().unwrap(), None);
    }

    #[test]
    fn a_saved_code_comes_back_after_a_restart_and_is_sealed_on_disk() {
        let dir = TempDir::new().unwrap();
        store(dir.path()).save(TOKEN).unwrap();

        assert_eq!(store(dir.path()).load().unwrap().as_deref(), Some(TOKEN));
        let on_disk = fs::read_to_string(dir.path().join("beta_access.json")).unwrap();
        if cfg!(windows) {
            assert!(!on_disk.contains(TOKEN), "the code is not in the clear");
        }
    }

    #[test]
    fn a_new_code_replaces_the_saved_one() {
        let dir = TempDir::new().unwrap();
        store(dir.path()).save(TOKEN).unwrap();
        let other = "0123456789ABCDEFGHIJKLMNOPQRSTUVWXYZabcdefg";
        store(dir.path()).save(other).unwrap();

        assert_eq!(store(dir.path()).load().unwrap().as_deref(), Some(other));
    }

    #[test]
    fn a_malformed_code_is_refused_and_nothing_is_written() {
        let dir = TempDir::new().unwrap();

        for bad in [
            "",
            "short",
            "has spaces in it, but is the right length.!",
            &TOKEN[..42],
        ] {
            assert_eq!(
                store(dir.path()).save(bad).unwrap_err().code(),
                "beta.token_invalid",
                "{bad}"
            );
        }
        assert!(!dir.path().join("beta_access.json").exists());
    }

    #[test]
    fn a_record_that_cannot_be_opened_is_an_error_and_is_left_as_it_is() {
        let dir = TempDir::new().unwrap();
        let file = dir.path().join("beta_access.json");
        let broken = r#"{"schema_version":1,"access_token":"not-sealed-by-cortex"}"#;
        fs::write(&file, broken).unwrap();

        assert_eq!(store(dir.path()).load().unwrap_err().code(), CORRUPT_RECORD);
        assert_eq!(fs::read_to_string(&file).unwrap(), broken);
    }
}
