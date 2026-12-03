//! The beta access token of this install: the activation code of the beta page, which Cortex asks for the first time
//! it starts. It is kept sealed with DPAPI for this Windows user, like the MCP token (SEC-002), so it is never in the
//! clear on disk. It is kept as `beta_access.json` beside the preferences in the default data directory.

use std::path::PathBuf;
use std::sync::Arc;
use std::time::Duration;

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
            return Err(malformed(correlation_id));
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

/// Where the beta service checks an activation code (the activation screen asks the same).
pub const BETA_ACCESS_URL: &str = "https://eooxtbkemotkrgvalman.supabase.co/functions/v1/beta/access";
const VERIFY_TIMEOUT: Duration = Duration::from_secs(15);

/// Asks the beta service whether `token` is an activation code it issued. The host asks before it keeps a code: the
/// check of the activation screen alone let any code of the right form open the app (QA S-01). Only the activation
/// asks; a start does not, so a beta user who is offline keeps working.
pub fn verify_with_service(token: &str) -> Result<(), CortexError> {
    verify_at(BETA_ACCESS_URL, token)
}

fn verify_at(url: &str, token: &str) -> Result<(), CortexError> {
    let correlation_id = &CorrelationId::generate(&UuidV7Ids);
    if !well_formed(token) {
        return Err(malformed(correlation_id));
    }
    let refused = |code: &'static str, message: String, remediation: &str| {
        CortexError::new(code, ErrorCategory::User, message, correlation_id).with_remediation(remediation)
    };
    match crate::supabase_auth::agent(VERIFY_TIMEOUT)
        .post(url)
        .send_json(json!({ "token": token }))
    {
        Ok(response) => {
            let body = response.into_json::<serde_json::Value>().unwrap_or_default();
            if body["ok"].as_bool() == Some(true) {
                Ok(())
            } else {
                Err(refused(
                    "beta.code_rejected",
                    "The beta service did not accept this activation code".to_owned(),
                    "Copy the code again from the beta page, or ask for a new one.",
                ))
            }
        }
        Err(ureq::Error::Status(401, _)) => Err(refused(
            "beta.code_rejected",
            "The beta service did not accept this activation code".to_owned(),
            "Copy the code again from the beta page, or ask for a new one.",
        )),
        Err(ureq::Error::Status(429, _)) => Err(refused(
            "beta.rate_limited",
            "The beta service is asked too often right now".to_owned(),
            "Wait a minute, then try again.",
        )),
        Err(ureq::Error::Status(status, _)) => Err(CortexError::new(
            "beta.service_failed",
            ErrorCategory::Integration,
            format!("The beta service answered with HTTP {status}"),
            correlation_id,
        )
        .with_remediation("Try again in a few minutes.")),
        Err(ureq::Error::Transport(transport)) => Err(CortexError::new(
            "beta.unreachable",
            ErrorCategory::Integration,
            "Cortex could not reach the beta service to check the activation code",
            correlation_id,
        )
        .with_remediation("Check the internet connection, then try again.")
        .with_cause(std::io::Error::other(transport.to_string()))),
    }
}

fn malformed(correlation_id: &CorrelationId) -> CortexError {
    CortexError::new(
        "beta.token_invalid",
        ErrorCategory::User,
        format!("The activation code must be {TOKEN_CHARS} characters of letters, digits, '-' and '_'"),
        correlation_id,
    )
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

    /// A one-request HTTP server that answers `status` and `body`; its URL, and what it was sent.
    fn beta_service(status: u16, body: &'static str) -> (String, std::thread::JoinHandle<String>) {
        use std::io::{Read, Write};
        let listener = std::net::TcpListener::bind(("127.0.0.1", 0)).unwrap();
        let url = format!("http://{}/access", listener.local_addr().unwrap());
        let served = std::thread::spawn(move || {
            let (mut socket, _) = listener.accept().unwrap();
            let mut request = Vec::new();
            let mut chunk = [0; 4096];
            while !String::from_utf8_lossy(&request).contains("\"token\"") {
                let read = socket.read(&mut chunk).unwrap();
                if read == 0 {
                    break;
                }
                request.extend_from_slice(&chunk[..read]);
            }
            let reply = format!(
                "HTTP/1.1 {status} X\r\nContent-Type: application/json\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{body}",
                body.len()
            );
            socket.write_all(reply.as_bytes()).unwrap();
            String::from_utf8_lossy(&request).into_owned()
        });
        (url, served)
    }

    #[test]
    fn the_service_must_accept_a_code_before_it_counts() {
        let (url, served) = beta_service(200, r#"{"ok":true}"#);
        verify_at(&url, TOKEN).unwrap();
        assert!(served.join().unwrap().contains(TOKEN), "the code is what is checked");

        let (url, served) = beta_service(401, r#"{"ok":false}"#);
        assert_eq!(verify_at(&url, TOKEN).unwrap_err().code(), "beta.code_rejected");
        served.join().unwrap();

        let (url, served) = beta_service(200, r#"{"ok":false}"#);
        assert_eq!(verify_at(&url, TOKEN).unwrap_err().code(), "beta.code_rejected");
        served.join().unwrap();

        let (url, served) = beta_service(503, "{}");
        assert_eq!(verify_at(&url, TOKEN).unwrap_err().code(), "beta.service_failed");
        served.join().unwrap();
    }
}
