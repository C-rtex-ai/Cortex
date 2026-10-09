//! Secrets (ADR 0008): the generator behind the `SecretPort` and the user
//! token of the MCP surface, which lives in the `mcp` record (`mcp.json`).

use std::path::Path;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::ports::{SecretPort, StoragePort};
use cortex_domain::secret::Secret;
use serde::Deserialize;
use serde_json::json;
use uuid::Uuid;

use crate::storage;

/// Storage key of the MCP record (`mcp.json` in the data directory).
pub const MCP_RECORD: &str = "mcp";
const MCP_SCHEMA_VERSION: u32 = 1;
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

/// The shape of the `mcp` record.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct McpRecord {
    user_token: String,
}

/// Reads the user token of the MCP surface, the credential of the person who
/// owns this installation. The first start with the MCP enabled creates it
/// with `secrets` and persists it. A record that is not a valid token fails
/// with `mcp.token_record_invalid`, which names the file to delete: the token
/// is never replaced behind the user's back, because every client configured
/// with it would stop working without notice. The token is never part of a
/// message.
pub fn load_or_create_user_token(
    storage: &dyn StoragePort,
    mcp_file: &Path,
    secrets: &dyn SecretPort,
    correlation_id: &CorrelationId,
) -> Result<Secret, CortexError> {
    let fields = match storage.read_record(MCP_RECORD, MCP_SCHEMA_VERSION, correlation_id) {
        Ok(Some(fields)) => fields,
        Ok(None) => {
            let token = secrets.new_secret();
            storage.write_record(
                MCP_RECORD,
                MCP_SCHEMA_VERSION,
                &json!({ "user_token": token.expose() }),
                correlation_id,
            )?;
            return Ok(token);
        }
        Err(error)
            if error.code() == storage::CORRUPT_RECORD
                || error.code() == storage::UNSUPPORTED_SCHEMA_VERSION =>
        {
            let reason = error.message().to_owned();
            return Err(invalid(mcp_file, &reason, correlation_id).with_cause(error));
        }
        Err(error) => return Err(error),
    };
    let record: McpRecord = serde_path_to_error::deserialize(fields).map_err(|error| {
        let reason = match error.path().to_string().as_str() {
            "." => error.inner().to_string(),
            field => format!("`{field}`: {}", error.inner()),
        };
        invalid(mcp_file, &reason, correlation_id).with_cause(error)
    })?;
    let well_formed = record.user_token.len() == SECRET_CHARS
        && record
            .user_token
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'));
    if !well_formed {
        return Err(invalid(
            mcp_file,
            &format!("`user_token` must be {SECRET_CHARS} lowercase hexadecimal characters"),
            correlation_id,
        ));
    }
    Ok(Secret::new(record.user_token))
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
    use crate::storage::FileStorage;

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

    fn load(dir: &Path) -> Result<Secret, CortexError> {
        let storage = FileStorage::new(dir.to_path_buf(), Arc::new(LocalFilesystem));
        let file = storage.record_path(MCP_RECORD);
        load_or_create_user_token(
            &storage,
            &file,
            &FixedSecret,
            &CorrelationId::generate(&FixedId),
        )
    }

    fn write_record(dir: &Path, contents: &Value) {
        fs::write(dir.join("mcp.json"), contents.to_string()).unwrap();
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
    fn the_first_load_creates_and_persists_the_token_and_later_loads_return_it() {
        let dir = tempfile::tempdir().unwrap();

        let created = load(dir.path()).unwrap();

        assert!(created.matches(TOKEN));
        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("mcp.json")).unwrap()).unwrap();
        assert_eq!(on_disk, json!({"schema_version": 1, "user_token": TOKEN}));
        let other = "f".repeat(64);
        write_record(
            dir.path(),
            &json!({"schema_version": 1, "user_token": other}),
        );
        assert!(
            load(dir.path()).unwrap().matches(&other),
            "an existing token is kept, never regenerated"
        );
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
            json!({"schema_version": 2, "user_token": TOKEN}),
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
