//! Secrets (ADR 0008): the generator behind the `SecretPort` and the user
//! token of the MCP surface, which lives in the `mcp` record (`mcp.json`),
//! sealed with DPAPI and off until the user turns it on (SEC-002).

use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{SecretPort, StoragePort, UserToken, UserTokenStore};
use cortex_domain::secret::Secret;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::dpapi;
use crate::storage::{self, FileStorage};

/// Storage key of the MCP record (`mcp.json` in the data directory).
pub const MCP_RECORD: &str = "mcp";
/// 2 seals the token and records whether local clients may use it; a record
/// of 1 (the token in the clear) is moved to 2 when read, turned off.
const MCP_SCHEMA_VERSION: u32 = 2;
const LEGACY_SCHEMA_VERSION: u32 = 1;
/// Characters of a secret: two UUID v4 without hyphens.
const SECRET_CHARS: usize = 64;

/// Secrets of 244 random bits, from the operating system's CSPRNG: two UUID
/// v4 (which `uuid` fills through `getrandom`; 6 bits of each are fixed by the
/// format) written as 64 lowercase hex characters.
pub struct RandomSecrets;

impl SecretPort for RandomSecrets {
    fn new_secret(&self) -> Secret {
        Secret::new(format!(
            "{}{}",
            Uuid::new_v4().simple(),
            Uuid::new_v4().simple()
        ))
    }
}

/// The shape of the `mcp` record: the token sealed (`dpapi:<hex>`).
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpRecord {
    local_token_enabled: bool,
    user_token: String,
}

/// The `mcp` record of schema 1, with the token in the clear.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct LegacyMcpRecord {
    user_token: String,
}

/// Reads the user token of the MCP surface, the credential of the person who
/// owns this installation. The first start with the MCP enabled creates it
/// with `secrets`, off, and persists it; a record of schema 1 is sealed and
/// turned off (SEC-002), keeping its value. A record that is not a valid
/// token fails with `mcp.token_record_invalid`, which names the file to
/// delete: the token is never replaced behind the user's back, because every
/// client configured with it would stop working without notice. The token is
/// never part of a message.
pub fn load_or_create_user_token(
    storage: &dyn StoragePort,
    mcp_file: &Path,
    secrets: &dyn SecretPort,
    correlation_id: &CorrelationId,
) -> Result<UserToken, CortexError> {
    let fields = match storage.read_record(MCP_RECORD, MCP_SCHEMA_VERSION, correlation_id) {
        Ok(Some(fields)) => fields,
        Ok(None) => {
            let token = UserToken {
                token: secrets.new_secret(),
                enabled: false,
            };
            save(storage, &token, correlation_id)?;
            return Ok(token);
        }
        Err(error) if error.code() == storage::UNSUPPORTED_SCHEMA_VERSION => {
            let token = migrate(storage, correlation_id)
                .map_err(|reason| invalid(mcp_file, &reason, correlation_id).with_cause(error))?;
            save(storage, &token, correlation_id)?;
            return Ok(token);
        }
        Err(error) if error.code() == storage::CORRUPT_RECORD => {
            let reason = error.message().to_owned();
            return Err(invalid(mcp_file, &reason, correlation_id).with_cause(error));
        }
        Err(error) => return Err(error),
    };
    let token = parse::<McpRecord>(fields).and_then(|record| {
        let value = dpapi::unseal(&record.user_token).map_err(|_| {
            "`user_token` cannot be opened by this Windows user on this machine".to_owned()
        })?;
        Ok(UserToken {
            token: well_formed(value)?,
            enabled: record.local_token_enabled,
        })
    });
    token.map_err(|reason| invalid(mcp_file, &reason, correlation_id))
}

/// A record of schema 1, to be sealed into schema 2 and turned off: a token
/// that sat in the clear may have been read, so a local client needs the
/// user's go-ahead. `Err` is why it is not a valid record of schema 1 either.
fn migrate(storage: &dyn StoragePort, correlation_id: &CorrelationId) -> Result<UserToken, String> {
    let fields = match storage.read_record(MCP_RECORD, LEGACY_SCHEMA_VERSION, correlation_id) {
        Ok(Some(fields)) => fields,
        Ok(None) => return Err("the record disappeared while it was read".to_owned()),
        Err(error) => return Err(error.message().to_owned()),
    };
    let record = parse::<LegacyMcpRecord>(fields)?;
    Ok(UserToken {
        token: well_formed(record.user_token)?,
        enabled: false,
    })
}

/// The record, or what is wrong with it (never a value).
fn parse<T: serde::de::DeserializeOwned>(fields: serde_json::Value) -> Result<T, String> {
    serde_path_to_error::deserialize(fields).map_err(|error| {
        match error.path().to_string().as_str() {
            "." => error.inner().to_string(),
            field => format!("`{field}`: {}", error.inner()),
        }
    })
}

fn well_formed(value: String) -> Result<Secret, String> {
    let well_formed = value.len() == SECRET_CHARS
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !well_formed {
        return Err(format!(
            "`user_token` must be {SECRET_CHARS} lowercase hexadecimal characters"
        ));
    }
    Ok(Secret::new(value))
}

fn save(
    storage: &dyn StoragePort,
    token: &UserToken,
    correlation_id: &CorrelationId,
) -> Result<(), CortexError> {
    let sealed = dpapi::seal(token.token.expose()).map_err(|error| {
        CortexError::new(
            "mcp.token_not_sealed",
            ErrorCategory::Integration,
            "The MCP user token could not be sealed for this Windows user",
            correlation_id,
        )
        .with_cause(error)
    })?;
    storage.write_record(
        MCP_RECORD,
        MCP_SCHEMA_VERSION,
        &json!({ "local_token_enabled": token.enabled, "user_token": sealed }),
        correlation_id,
    )
}

/// The `mcp` record as the store of the user token: the MCP screen turns it
/// on or off and regenerates it while Cortex runs.
pub struct FileUserTokenStore {
    storage: Arc<FileStorage>,
}

impl FileUserTokenStore {
    pub fn new(storage: Arc<FileStorage>) -> Self {
        Self { storage }
    }

    pub fn file(&self) -> PathBuf {
        self.storage.record_path(MCP_RECORD)
    }
}

impl UserTokenStore for FileUserTokenStore {
    fn save(&self, token: &UserToken, correlation_id: &CorrelationId) -> Result<(), CortexError> {
        save(self.storage.as_ref(), token, correlation_id)
    }
}

fn invalid(mcp_file: &Path, reason: &str, correlation_id: &CorrelationId) -> CortexError {
    let file = mcp_file.display();
    CortexError::new(
        "mcp.token_record_invalid",
        ErrorCategory::User,
        format!("The MCP token record {file} is not valid: {reason}"),
        correlation_id,
    )
    .with_remediation(format!(
        "Delete {file} and restart Cortex to create a new token, then update the MCP clients \
         that use the old one."
    ))
}

#[cfg(test)]
mod tests {
    use std::collections::HashSet;
    use std::error::Error as _;
    use std::fs;
    use std::sync::Arc;

    use cortex_domain::ports::IdPort;
    use serde_json::{Value, json};

    use super::*;
    use crate::filesystem::LocalFilesystem;

    const TOKEN: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-mcp".to_owned()
        }
    }

    struct FixedSecret;

    impl SecretPort for FixedSecret {
        fn new_secret(&self) -> Secret {
            Secret::new(TOKEN)
        }
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn storage(dir: &Path) -> Arc<FileStorage> {
        Arc::new(FileStorage::new(
            dir.to_path_buf(),
            Arc::new(LocalFilesystem),
        ))
    }

    fn load(dir: &Path) -> Result<UserToken, CortexError> {
        let storage = storage(dir);
        let file = storage.record_path(MCP_RECORD);
        load_or_create_user_token(storage.as_ref(), &file, &FixedSecret, &cid())
    }

    fn write_record(dir: &Path, contents: &Value) {
        fs::write(dir.join("mcp.json"), contents.to_string()).unwrap();
    }

    fn on_disk(dir: &Path) -> Value {
        serde_json::from_slice(&fs::read(dir.join("mcp.json")).unwrap()).unwrap()
    }

    #[test]
    fn a_secret_is_64_lowercase_hex_characters_and_never_repeats() {
        let secrets: HashSet<String> = (0..1000)
            .map(|_| RandomSecrets.new_secret().expose().to_owned())
            .collect();

        assert_eq!(secrets.len(), 1000);
        for secret in &secrets {
            assert_eq!(secret.len(), 64);
            assert!(
                secret
                    .bytes()
                    .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f')),
                "{secret}"
            );
        }
    }

    #[test]
    fn the_first_load_creates_the_token_off_and_sealed_and_later_loads_return_it() {
        let dir = tempfile::tempdir().unwrap();

        let created = load(dir.path()).unwrap();

        assert!(created.token.matches(TOKEN));
        assert!(!created.enabled, "a local client needs the user's go-ahead");
        let record = on_disk(dir.path());
        assert_eq!(record["schema_version"], 2);
        assert_eq!(record["local_token_enabled"], false);
        assert!(
            !record.to_string().contains(TOKEN),
            "the token is never on disk in the clear: {record}"
        );
        let again = load(dir.path()).unwrap();
        assert!(again.token.matches(TOKEN), "an existing token is kept");
        assert!(!again.enabled);
    }

    #[test]
    fn the_store_saves_a_switch_and_a_new_token_that_the_next_load_reads() {
        let dir = tempfile::tempdir().unwrap();
        load(dir.path()).unwrap();
        let other = "f".repeat(64);

        FileUserTokenStore::new(storage(dir.path()))
            .save(
                &UserToken {
                    token: Secret::new(other.clone()),
                    enabled: true,
                },
                &cid(),
            )
            .unwrap();

        let loaded = load(dir.path()).unwrap();
        assert!(loaded.token.matches(&other));
        assert!(loaded.enabled);
        assert!(!on_disk(dir.path()).to_string().contains(&other));
    }

    /// A token of schema 1 sat in the clear: it keeps its value, so a client
    /// configured with it works again once the user turns it on, but it is
    /// sealed and off from now on (SEC-002).
    #[test]
    fn a_record_of_schema_1_is_sealed_and_turned_off_keeping_its_value() {
        let dir = tempfile::tempdir().unwrap();
        let other = "e".repeat(64);
        write_record(
            dir.path(),
            &json!({"schema_version": 1, "user_token": other}),
        );

        let loaded = load(dir.path()).unwrap();

        assert!(loaded.token.matches(&other));
        assert!(!loaded.enabled);
        let record = on_disk(dir.path());
        assert_eq!(record["schema_version"], 2);
        assert!(!record.to_string().contains(&other), "{record}");
    }

    #[test]
    fn a_record_that_is_not_a_valid_token_names_the_file_to_delete_and_hides_the_value() {
        let secret = "SECRET-NOT-HEX-0123456789";
        let cases = [
            json!({"schema_version": 1, "user_token": secret}),
            json!({"schema_version": 1, "user_token": TOKEN.to_uppercase()}),
            json!({"schema_version": 1, "user_token": &TOKEN[1..]}),
            json!({"schema_version": 1, "user_token": 7}),
            json!({"schema_version": 1}),
            json!({"schema_version": 1, "user_token": TOKEN, "extra": secret}),
            json!({"schema_version": 2, "local_token_enabled": true, "user_token": TOKEN}),
            json!({"schema_version": 2, "user_token": dpapi::seal(TOKEN).unwrap()}),
            json!({"schema_version": 3, "user_token": TOKEN}),
        ];
        for record in cases {
            let dir = tempfile::tempdir().unwrap();
            write_record(dir.path(), &record);

            let error = load(dir.path()).unwrap_err();

            assert_eq!(error.code(), "mcp.token_record_invalid", "{record}");
            assert_eq!(error.category(), ErrorCategory::User);
            assert!(error.remediation().unwrap().contains("Delete"), "{record}");
            assert!(error.remediation().unwrap().contains("mcp.json"));
            assert!(!error.message().contains(secret), "{}", error.message());
            assert!(!error.message().contains(TOKEN), "{}", error.message());
        }
    }

    #[test]
    fn a_malformed_file_is_the_same_error_with_the_storage_cause() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mcp.json"), "{ not json").unwrap();

        let error = load(dir.path()).unwrap_err();

        assert_eq!(error.code(), "mcp.token_record_invalid");
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<CortexError>())
            .unwrap();
        assert_eq!(cause.code(), storage::CORRUPT_RECORD);
    }
}
