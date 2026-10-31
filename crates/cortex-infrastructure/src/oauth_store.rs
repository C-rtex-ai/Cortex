//! The OAuth records of the MCP endpoint (ADR 0010): the clients the user
//! approved and their refresh tokens, in the `mcp_oauth` record
//! (`mcp_oauth.json`). The client secrets and refresh tokens are sealed with
//! DPAPI for the current user (SEC-002), like the token of `mcp.json`; a
//! record of schema 1, with them in the clear, is still read, and the next
//! save seals it.

use std::collections::HashSet;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cortex_domain::error::{CortexError, ErrorCategory};
use cortex_domain::ids::CorrelationId;
use cortex_domain::oauth::{
    ApprovedClient, ClientAuthMethod, OAuthRecords, OAuthStore, RefreshGrant,
};
use cortex_domain::ports::StoragePort;
use cortex_domain::secret::Secret;
use cortex_domain::time::Timestamp;
use serde::{Deserialize, Serialize};
use serde_json::Value;

use crate::dpapi;
use crate::storage::{self, FileStorage};

/// Storage key of the OAuth record (`mcp_oauth.json` in the data directory).
pub const OAUTH_RECORD: &str = "mcp_oauth";
const SCHEMA_VERSION: u32 = 2;
/// The same record with its secrets in the clear.
const CLEAR_SCHEMA_VERSION: u32 = 1;
/// Characters of a secret: two UUID v4 without hyphens.
const SECRET_CHARS: usize = 64;
const MAX_ID_CHARS: usize = 128;

/// The shape of the `mcp_oauth` record. Strict, like every record that holds
/// credentials: an unknown or missing field is a record to look at, not one
/// to guess about.
#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRecords {
    clients: Vec<StoredClient>,
    refresh_tokens: Vec<StoredRefreshToken>,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredClient {
    client_id: String,
    client_name: String,
    redirect_uris: Vec<String>,
    token_endpoint_auth_method: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    client_secret: Option<String>,
    authorized_at: i64,
}

#[derive(Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct StoredRefreshToken {
    token: String,
    client_id: String,
    expires_at: i64,
}

/// `OAuthStore` over the storage port. Nothing is written until the first
/// client is approved.
pub struct FileOAuthStore {
    storage: Arc<FileStorage>,
}

impl FileOAuthStore {
    pub fn new(storage: Arc<FileStorage>) -> Self {
        Self { storage }
    }

    fn file(&self) -> PathBuf {
        self.storage.record_path(OAUTH_RECORD)
    }
}

impl OAuthStore for FileOAuthStore {
    fn load(&self, correlation_id: &CorrelationId) -> Result<OAuthRecords, CortexError> {
        let file = self.file();
        let read = |version| {
            self.storage
                .read_record(OAUTH_RECORD, version, correlation_id)
        };
        let (fields, sealed) = match read(SCHEMA_VERSION) {
            Ok(Some(fields)) => (fields, true),
            Ok(None) => return Ok(OAuthRecords::default()),
            Err(error) if error.code() == storage::UNSUPPORTED_SCHEMA_VERSION => {
                match read(CLEAR_SCHEMA_VERSION) {
                    Ok(Some(fields)) => (fields, false),
                    Ok(None) => return Ok(OAuthRecords::default()),
                    Err(_) => {
                        let reason = error.message().to_owned();
                        return Err(invalid(&file, &reason, correlation_id).with_cause(error));
                    }
                }
            }
            Err(error) if error.code() == storage::CORRUPT_RECORD => {
                let reason = error.message().to_owned();
                return Err(invalid(&file, &reason, correlation_id).with_cause(error));
            }
            Err(error) => return Err(error),
        };
        let stored: StoredRecords = serde_path_to_error::deserialize(fields).map_err(|error| {
            let reason = match error.path().to_string().as_str() {
                "." => error.inner().to_string(),
                field => format!("`{field}`: {}", error.inner()),
            };
            invalid(&file, &reason, correlation_id).with_cause(error)
        })?;
        let stored = if sealed { unseal(stored) } else { Ok(stored) };
        stored
            .and_then(into_records)
            .map_err(|reason| invalid(&file, &reason, correlation_id))
    }

    fn save(
        &self,
        records: &OAuthRecords,
        correlation_id: &CorrelationId,
    ) -> Result<(), CortexError> {
        let seal = |secret: &Secret| {
            dpapi::seal(secret.expose()).map_err(|error| {
                CortexError::new(
                    "mcp.oauth_not_sealed",
                    ErrorCategory::Integration,
                    "An MCP OAuth secret could not be sealed for this Windows user",
                    correlation_id,
                )
                .with_cause(error)
            })
        };
        let mut clients = Vec::with_capacity(records.clients.len());
        for client in &records.clients {
            clients.push(StoredClient {
                client_id: client.client_id.clone(),
                client_name: client.client_name.clone(),
                redirect_uris: client.redirect_uris.clone(),
                token_endpoint_auth_method: client.auth_method.as_str().to_owned(),
                client_secret: client.client_secret.as_ref().map(seal).transpose()?,
                authorized_at: client.authorized_at.as_unix_millis(),
            });
        }
        let mut refresh_tokens = Vec::with_capacity(records.refresh_tokens.len());
        for grant in &records.refresh_tokens {
            refresh_tokens.push(StoredRefreshToken {
                token: seal(&grant.token)?,
                client_id: grant.client_id.clone(),
                expires_at: grant.expires_at.as_unix_millis(),
            });
        }
        let stored = StoredRecords {
            clients,
            refresh_tokens,
        };
        let fields: Value = serde_json::to_value(&stored).map_err(|error| {
            CortexError::new(
                "storage.serialize_failed",
                ErrorCategory::Internal,
                format!("Record \"{OAUTH_RECORD}\" could not be serialized"),
                correlation_id,
            )
            .with_cause(error)
        })?;
        self.storage
            .write_record(OAUTH_RECORD, SCHEMA_VERSION, &fields, correlation_id)
    }
}

/// The record with its secrets opened, or what is wrong with it.
fn unseal(mut stored: StoredRecords) -> Result<StoredRecords, String> {
    let open = |value: &str| {
        dpapi::unseal(value).map_err(|_| {
            "a secret cannot be opened by this Windows user on this machine".to_owned()
        })
    };
    for client in &mut stored.clients {
        if let Some(secret) = &client.client_secret {
            client.client_secret = Some(open(secret)?);
        }
    }
    for grant in &mut stored.refresh_tokens {
        grant.token = open(&grant.token)?;
    }
    Ok(stored)
}

/// The records of what was read, or what is wrong with it (without the
/// values: they are secrets).
fn into_records(stored: StoredRecords) -> Result<OAuthRecords, String> {
    let mut ids = HashSet::new();
    let mut clients = Vec::with_capacity(stored.clients.len());
    for client in stored.clients {
        if !is_identifier(&client.client_id) {
            return Err("a `client_id` is empty, too long or has unusual characters".to_owned());
        }
        if !ids.insert(client.client_id.clone()) {
            return Err("a `client_id` appears more than once".to_owned());
        }
        let Some(auth_method) = ClientAuthMethod::parse(&client.token_endpoint_auth_method) else {
            return Err(format!(
                "the client {} has an unknown `token_endpoint_auth_method`",
                client.client_id
            ));
        };
        if client.redirect_uris.is_empty() {
            return Err(format!(
                "the client {} has no `redirect_uris`",
                client.client_id
            ));
        }
        let client_secret = match (auth_method.has_secret(), client.client_secret) {
            (false, None) => None,
            (true, Some(secret)) if is_secret(&secret) => Some(Secret::new(secret)),
            (true, _) => {
                return Err(format!(
                    "the client {} needs a `client_secret` of {SECRET_CHARS} lowercase \
                     hexadecimal characters",
                    client.client_id
                ));
            }
            (false, Some(_)) => {
                return Err(format!(
                    "the client {} has a `client_secret` but authenticates with `none`",
                    client.client_id
                ));
            }
        };
        clients.push(ApprovedClient {
            client_id: client.client_id,
            client_name: client.client_name,
            redirect_uris: client.redirect_uris,
            auth_method,
            client_secret,
            authorized_at: Timestamp::from_unix_millis(client.authorized_at),
        });
    }
    let mut tokens = HashSet::new();
    let mut refresh_tokens = Vec::with_capacity(stored.refresh_tokens.len());
    for grant in stored.refresh_tokens {
        if !is_secret(&grant.token) {
            return Err(format!(
                "a refresh `token` must be {SECRET_CHARS} lowercase hexadecimal characters"
            ));
        }
        if !ids.contains(&grant.client_id) {
            return Err("a refresh token belongs to a client that is not in `clients`".to_owned());
        }
        if !tokens.insert(grant.token.clone()) {
            return Err("a refresh `token` appears more than once".to_owned());
        }
        refresh_tokens.push(RefreshGrant {
            token: Secret::new(grant.token),
            client_id: grant.client_id,
            expires_at: Timestamp::from_unix_millis(grant.expires_at),
        });
    }
    Ok(OAuthRecords {
        clients,
        refresh_tokens,
    })
}

fn is_identifier(value: &str) -> bool {
    !value.is_empty() && value.len() <= MAX_ID_CHARS && value.bytes().all(|b| b.is_ascii_graphic())
}

fn is_secret(value: &str) -> bool {
    value.len() == SECRET_CHARS
        && value
            .bytes()
            .all(|byte| matches!(byte, b'0'..=b'9' | b'a'..=b'f'))
}

fn invalid(file: &Path, reason: &str, correlation_id: &CorrelationId) -> CortexError {
    let file = file.display();
    CortexError::new(
        "mcp.oauth_record_invalid",
        ErrorCategory::User,
        format!("The MCP OAuth record {file} is not valid: {reason}"),
        correlation_id,
    )
    .with_remediation(format!(
        "Delete {file} and try again: the remote MCP clients have to be authorized again."
    ))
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

    const SECRET_A: &str = "0123456789abcdef0123456789abcdef0123456789abcdef0123456789abcdef";
    const SECRET_B: &str = "fedcba9876543210fedcba9876543210fedcba9876543210fedcba9876543210";

    struct FixedId;

    impl IdPort for FixedId {
        fn new_id(&self) -> String {
            "corr-oauth".to_owned()
        }
    }

    fn cid() -> CorrelationId {
        CorrelationId::generate(&FixedId)
    }

    fn store(dir: &Path) -> FileOAuthStore {
        FileOAuthStore::new(Arc::new(FileStorage::new(
            dir.to_path_buf(),
            Arc::new(LocalFilesystem),
        )))
    }

    fn write_record(dir: &Path, contents: &Value) {
        fs::write(dir.join("mcp_oauth.json"), contents.to_string()).unwrap();
    }

    fn client(method: &str, secret: Option<&str>) -> Value {
        let mut client = json!({
            "client_id": "client-1",
            "client_name": "ChatGPT",
            "redirect_uris": ["https://chatgpt.com/connector/oauth/callback"],
            "token_endpoint_auth_method": method,
            "authorized_at": 1_700_000_000_000_i64,
        });
        if let Some(secret) = secret {
            client["client_secret"] = json!(secret);
        }
        client
    }

    fn record(clients: Vec<Value>, refresh_tokens: Vec<Value>) -> Value {
        json!({"schema_version": 1, "clients": clients, "refresh_tokens": refresh_tokens})
    }

    fn refresh(token: &str, client_id: &str) -> Value {
        json!({"token": token, "client_id": client_id, "expires_at": 1_800_000_000_000_i64})
    }

    #[test]
    fn nothing_is_stored_until_the_first_save() {
        let dir = tempfile::tempdir().unwrap();

        let loaded = store(dir.path()).load(&cid()).unwrap();

        assert!(loaded.clients.is_empty());
        assert!(loaded.refresh_tokens.is_empty());
        assert!(!dir.path().join("mcp_oauth.json").exists());
    }

    #[test]
    fn clients_and_refresh_tokens_survive_a_save_and_a_new_load() {
        let dir = tempfile::tempdir().unwrap();
        let records = OAuthRecords {
            clients: vec![
                ApprovedClient {
                    client_id: "client-1".to_owned(),
                    client_name: "ChatGPT".to_owned(),
                    redirect_uris: vec!["https://chatgpt.com/cb".to_owned()],
                    auth_method: ClientAuthMethod::ClientSecretBasic,
                    client_secret: Some(Secret::new(SECRET_A)),
                    authorized_at: Timestamp::from_unix_millis(5),
                },
                ApprovedClient {
                    client_id: "client-2".to_owned(),
                    client_name: "Local".to_owned(),
                    redirect_uris: vec!["http://127.0.0.1:9/cb".to_owned()],
                    auth_method: ClientAuthMethod::None,
                    client_secret: None,
                    authorized_at: Timestamp::from_unix_millis(6),
                },
            ],
            refresh_tokens: vec![RefreshGrant {
                token: Secret::new(SECRET_B),
                client_id: "client-1".to_owned(),
                expires_at: Timestamp::from_unix_millis(99),
            }],
        };

        store(dir.path()).save(&records, &cid()).unwrap();
        let loaded = store(dir.path()).load(&cid()).unwrap();

        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("mcp_oauth.json")).unwrap()).unwrap();
        assert_eq!(on_disk["schema_version"], 2);
        assert!(on_disk["clients"][0]["client_secret"].is_string());
        assert!(on_disk["clients"][1].get("client_secret").is_none());
        for secret in [SECRET_A, SECRET_B] {
            assert!(
                !on_disk.to_string().contains(secret),
                "no secret on disk in the clear: {on_disk}"
            );
        }
        assert_eq!(loaded.clients.len(), 2);
        let first = &loaded.clients[0];
        assert_eq!(first.client_id, "client-1");
        assert_eq!(first.client_name, "ChatGPT");
        assert_eq!(first.redirect_uris, ["https://chatgpt.com/cb"]);
        assert_eq!(first.auth_method, ClientAuthMethod::ClientSecretBasic);
        assert!(first.client_secret.as_ref().unwrap().matches(SECRET_A));
        assert_eq!(first.authorized_at, Timestamp::from_unix_millis(5));
        assert_eq!(loaded.clients[1].auth_method, ClientAuthMethod::None);
        assert!(loaded.clients[1].client_secret.is_none());
        assert_eq!(loaded.refresh_tokens.len(), 1);
        assert!(loaded.refresh_tokens[0].token.matches(SECRET_B));
        assert_eq!(loaded.refresh_tokens[0].client_id, "client-1");
        assert_eq!(
            loaded.refresh_tokens[0].expires_at,
            Timestamp::from_unix_millis(99)
        );
    }

    #[test]
    fn a_record_that_is_not_valid_names_the_file_to_delete_and_hides_the_values() {
        let cases = [
            record(vec![client("none", Some(SECRET_A))], vec![]),
            record(vec![client("client_secret_post", None)], vec![]),
            record(vec![client("client_secret_post", Some("short"))], vec![]),
            record(
                vec![client("client_secret_post", Some(&SECRET_A.to_uppercase()))],
                vec![],
            ),
            record(vec![client("private_key_jwt", None)], vec![]),
            record(vec![client("none", None), client("none", None)], vec![]),
            record(
                vec![client("none", None)],
                vec![refresh(SECRET_A, "someone-else")],
            ),
            record(
                vec![client("none", None)],
                vec![refresh(SECRET_A, "client-1"), refresh(SECRET_A, "client-1")],
            ),
            record(
                vec![client("none", None)],
                vec![refresh("not-hex", "client-1")],
            ),
            json!({"schema_version": 1, "clients": []}),
            json!({"schema_version": 1, "clients": [], "refresh_tokens": [], "extra": SECRET_A}),
            json!({"schema_version": 3, "clients": [], "refresh_tokens": []}),
            json!({"schema_version": 1, "clients": [{"client_id": "x"}], "refresh_tokens": []}),
            // Schema 2 holds its secrets sealed: one in the clear is refused.
            json!({
                "schema_version": 2,
                "clients": [client("client_secret_post", Some(SECRET_A))],
                "refresh_tokens": [],
            }),
        ];
        for case in cases {
            let dir = tempfile::tempdir().unwrap();
            write_record(dir.path(), &case);

            let error = store(dir.path()).load(&cid()).unwrap_err();

            assert_eq!(error.code(), "mcp.oauth_record_invalid", "{case}");
            assert_eq!(error.category(), ErrorCategory::User);
            let remediation = error.remediation().unwrap();
            assert!(remediation.contains("Delete"), "{case}");
            assert!(remediation.contains("mcp_oauth.json"), "{case}");
            for secret in [SECRET_A, SECRET_B] {
                assert!(!error.message().contains(secret), "{}", error.message());
            }
        }
    }

    #[test]
    fn a_malformed_file_is_the_same_error_with_the_storage_cause() {
        let dir = tempfile::tempdir().unwrap();
        fs::write(dir.path().join("mcp_oauth.json"), "{ not json").unwrap();

        let error = store(dir.path()).load(&cid()).unwrap_err();

        assert_eq!(error.code(), "mcp.oauth_record_invalid");
        let cause = error
            .source()
            .and_then(|source| source.downcast_ref::<CortexError>())
            .unwrap();
        assert_eq!(cause.code(), storage::CORRUPT_RECORD);
    }

    /// SEC-002: a record of schema 1 is read as it is, and the next save
    /// seals its secrets.
    #[test]
    fn a_record_with_secrets_in_the_clear_is_read_and_sealed_by_the_next_save() {
        let dir = tempfile::tempdir().unwrap();
        write_record(
            dir.path(),
            &record(
                vec![client("client_secret_post", Some(SECRET_A))],
                vec![refresh(SECRET_B, "client-1")],
            ),
        );

        let loaded = store(dir.path()).load(&cid()).unwrap();
        assert!(
            loaded.clients[0]
                .client_secret
                .as_ref()
                .unwrap()
                .matches(SECRET_A)
        );
        store(dir.path()).save(&loaded, &cid()).unwrap();

        let on_disk: Value =
            serde_json::from_slice(&fs::read(dir.path().join("mcp_oauth.json")).unwrap()).unwrap();
        assert_eq!(on_disk["schema_version"], 2);
        let text = on_disk.to_string();
        assert!(
            !text.contains(SECRET_A) && !text.contains(SECRET_B),
            "{text}"
        );
        let again = store(dir.path()).load(&cid()).unwrap();
        assert!(again.refresh_tokens[0].token.matches(SECRET_B));
    }

    #[test]
    fn a_record_with_a_client_and_no_tokens_is_valid() {
        let dir = tempfile::tempdir().unwrap();
        write_record(dir.path(), &record(vec![client("none", None)], vec![]));

        let loaded = store(dir.path()).load(&cid()).unwrap();

        assert_eq!(loaded.clients.len(), 1);
        assert!(loaded.refresh_tokens.is_empty());
    }
}
